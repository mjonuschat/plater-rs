use std::cmp::Ordering;

use geo::{BoundingRect, Coord, MultiPolygon, Rect};
use rayon::prelude::*;

use crate::footprint::{CANDIDATE_QUANTIZATION_STEP, quantize};
use crate::{BedShape, PackablePart, Placement, PlacementRotationStep, Plate};

use super::cache::PlateCache;
use super::geometry::{
    Bed, BoundsPrefilter, CIRCLE_BOUNDARY_SEED_COUNT, IndexedPlacedShape, bounds_prefilter,
    exact_feasible_transformed, footprint_matches_bounds, indexed_keep_out_shapes,
    required_bed_clearance, required_item_clearance, ring_anchors, transform,
};
use super::occupancy::{CandidateStamp, OCCUPANCY_GRID_CANDIDATE_TOLERANCE, OccupancyGridCache};

#[derive(Debug, Clone, Copy, PartialEq)]
struct Candidate {
    x: f64,
    y: f64,
    angle_degrees: u16,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct CandidateChoice {
    placement: Placement,
    bounds: Rect<f64>,
    candidate_index: usize,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct NestOptions {
    pub(super) occupancy_grid: bool,
}

pub(super) const DEFAULT_NEST_OPTIONS: NestOptions = NestOptions {
    occupancy_grid: true,
};

#[derive(Debug, Clone)]
struct CandidateProfile {
    width: f64,
    height: f64,
    aabb_is_exact: bool,
    stamp: Option<CandidateStamp>,
}

impl CandidateProfile {
    fn new(
        shape: &MultiPolygon<f64>,
        angle_degrees: u16,
        stamp_cell_size: Option<f64>,
    ) -> Option<Self> {
        let normalized = transform(
            shape,
            Placement {
                part_index: 0,
                x: 0.0,
                y: 0.0,
                rotation_degrees: angle_degrees,
            },
        );
        let bounds = normalized.bounding_rect()?;
        let stamp = stamp_cell_size
            .and_then(|cell_size| CandidateStamp::from_normalized(&normalized, cell_size));
        Some(Self {
            width: bounds.max().x - bounds.min().x,
            height: bounds.max().y - bounds.min().y,
            aabb_is_exact: footprint_matches_bounds(&normalized, bounds),
            stamp,
        })
    }

    fn bounds_at(&self, x: f64, y: f64) -> Rect<f64> {
        Rect::new(
            Coord { x, y },
            Coord {
                x: x + self.width,
                y: y + self.height,
            },
        )
    }
}

pub(super) struct PlacementSearch<'a> {
    pub(super) plate: &'a Plate,
    pub(super) bed: &'a Bed,
    pub(super) spacing: f64,
    pub(super) rotation_step: PlacementRotationStep,
    pub(super) parts: &'a [PackablePart],
    pub(super) part_index: usize,
    pub(super) plate_cache: &'a mut PlateCache,
    pub(super) options: NestOptions,
}

pub(super) fn best_placement_on_plate(search: PlacementSearch<'_>) -> Option<Placement> {
    let PlacementSearch {
        plate,
        bed,
        spacing,
        rotation_step,
        parts,
        part_index,
        plate_cache,
        options,
    } = search;

    debug_assert_eq!(plate.placements.len(), plate_cache.indexed_placed.len());

    let candidate_shape = &parts[part_index].footprint.occupied;
    let candidate_tolerance = parts[part_index].footprint.simplification_tolerance;
    let static_forbidden = indexed_keep_out_shapes(bed);
    let occupancy_grid_index = options.occupancy_grid.then(|| {
        plate_cache.ensure_occupancy_grid(
            bed,
            spacing,
            OCCUPANCY_GRID_CANDIDATE_TOLERANCE,
            &static_forbidden,
        )
    });
    let mut indexed_forbidden = static_forbidden;
    indexed_forbidden.extend_from_slice(&plate_cache.indexed_placed);
    let indexed_placed = &indexed_forbidden;
    let occupancy_grid = occupancy_grid_index.map(|index| &plate_cache.occupancy_grids[index]);
    let mut best: Option<(Placement, Rect<f64>)> = None;

    for angle_degrees in rotation_step.angles() {
        let Some(candidate_profile) = CandidateProfile::new(
            candidate_shape,
            angle_degrees,
            occupancy_grid.map(|grid| grid.cell_size),
        ) else {
            continue;
        };
        let candidates = generate_candidates(
            bed,
            spacing,
            indexed_placed,
            candidate_shape,
            candidate_tolerance,
            angle_degrees,
        );

        let context = SearchContext {
            part_index,
            candidate_profile: &candidate_profile,
            bed,
            spacing,
            candidate_tolerance,
            indexed_placed,
            candidate_shape,
            occupancy_grid,
            best,
        };

        let angle_best = candidates
            .par_iter()
            .enumerate()
            .filter_map(|(candidate_index, candidate)| {
                candidate_choice_if_feasible(&context, *candidate, candidate_index)
            })
            .reduce_with(better_candidate_choice);

        if let Some(choice) = angle_best
            && best.as_ref().is_none_or(|(current, current_bounds)| {
                compare_placement_key(choice.bounds, choice.placement, *current_bounds, *current)
                    == Ordering::Less
            })
        {
            best = Some((choice.placement, choice.bounds));
        }
    }

    best.map(|(placement, _)| placement)
}

struct SearchContext<'a> {
    part_index: usize,
    candidate_profile: &'a CandidateProfile,
    bed: &'a Bed,
    spacing: f64,
    candidate_tolerance: f64,
    indexed_placed: &'a [IndexedPlacedShape],
    candidate_shape: &'a MultiPolygon<f64>,
    occupancy_grid: Option<&'a OccupancyGridCache>,
    best: Option<(Placement, Rect<f64>)>,
}

fn candidate_choice_if_feasible(
    context: &SearchContext<'_>,
    candidate: Candidate,
    candidate_index: usize,
) -> Option<CandidateChoice> {
    let placement = Placement {
        part_index: context.part_index,
        x: candidate.x,
        y: candidate.y,
        rotation_degrees: candidate.angle_degrees,
    };
    let bounds = context
        .candidate_profile
        .bounds_at(placement.x, placement.y);
    if !placement_can_improve_best(bounds, placement, context.best) {
        return None;
    }

    let feasible = match bounds_prefilter(
        context.bed,
        context.spacing,
        context.candidate_tolerance,
        context.indexed_placed,
        bounds,
        context.candidate_profile.aabb_is_exact,
    ) {
        BoundsPrefilter::Reject => false,
        BoundsPrefilter::Clear => true,
        BoundsPrefilter::NeedsExact => {
            if let (Some(grid), Some(stamp)) = (
                context.occupancy_grid,
                context.candidate_profile.stamp.as_ref(),
            ) && grid.fast_reject(stamp, placement.x, placement.y)
            {
                return None;
            }

            let transformed = transform(context.candidate_shape, placement);
            exact_feasible_transformed(
                context.bed,
                context.spacing,
                context.candidate_tolerance,
                context.indexed_placed,
                &transformed,
            )
        }
    };
    feasible.then_some(CandidateChoice {
        placement,
        bounds,
        candidate_index,
    })
}

fn better_candidate_choice(left: CandidateChoice, right: CandidateChoice) -> CandidateChoice {
    match compare_placement_key(left.bounds, left.placement, right.bounds, right.placement) {
        Ordering::Less => left,
        Ordering::Greater => right,
        Ordering::Equal => {
            if left.candidate_index <= right.candidate_index {
                left
            } else {
                right
            }
        }
    }
}

fn placement_can_improve_best(
    candidate_bounds: Rect<f64>,
    candidate: Placement,
    best: Option<(Placement, Rect<f64>)>,
) -> bool {
    best.is_none_or(|(current, current_bounds)| {
        compare_placement_key(candidate_bounds, candidate, current_bounds, current)
            == Ordering::Less
    })
}

fn compare_placement_key(
    left_bounds: Rect<f64>,
    left: Placement,
    right_bounds: Rect<f64>,
    right: Placement,
) -> Ordering {
    quantize(left_bounds.max().y)
        .total_cmp(&quantize(right_bounds.max().y))
        .then_with(|| quantize(left_bounds.max().x).total_cmp(&quantize(right_bounds.max().x)))
        .then_with(|| quantize(left.y).total_cmp(&quantize(right.y)))
        .then_with(|| quantize(left.x).total_cmp(&quantize(right.x)))
        .then_with(|| left.rotation_degrees.cmp(&right.rotation_degrees))
}

fn generate_candidates(
    bed: &Bed,
    spacing: f64,
    placed: &[IndexedPlacedShape],
    candidate: &MultiPolygon<f64>,
    candidate_tolerance: f64,
    angle_degrees: u16,
) -> Vec<Candidate> {
    let bed_seed_clearance =
        required_bed_clearance(spacing, candidate_tolerance) + CANDIDATE_QUANTIZATION_STEP;
    let Some(candidate_bounds) = transform(
        candidate,
        Placement {
            part_index: 0,
            x: 0.0,
            y: 0.0,
            rotation_degrees: angle_degrees,
        },
    )
    .bounding_rect() else {
        return vec![];
    };

    let bed_xs = [
        bed.usable.left + bed_seed_clearance - candidate_bounds.min().x,
        bed.usable.right - bed_seed_clearance - candidate_bounds.max().x,
    ];
    let bed_ys = [
        bed.usable.bottom + bed_seed_clearance - candidate_bounds.min().y,
        bed.usable.top - bed_seed_clearance - candidate_bounds.max().y,
    ];

    let mut candidates = Vec::new();
    for x in bed_xs {
        for y in bed_ys {
            push_candidate(&mut candidates, bed, x, y, angle_degrees);
        }
    }
    if matches!(bed.shape, BedShape::Circle { .. }) {
        push_circular_bed_seeds(&mut candidates, bed, &candidate_bounds, angle_degrees);
    }

    for placed_shape in placed {
        let item_seed_clearance = required_item_clearance(
            spacing,
            candidate_tolerance,
            placed_shape.simplification_tolerance,
        ) + CANDIDATE_QUANTIZATION_STEP;
        for anchor in ring_anchors(&placed_shape.footprint) {
            let mut anchor_xs = Vec::with_capacity(4);
            for corner_x in [candidate_bounds.min().x, candidate_bounds.max().x] {
                anchor_xs.push(anchor.x - corner_x - item_seed_clearance);
                anchor_xs.push(anchor.x - corner_x + item_seed_clearance);
            }
            let mut anchor_ys = Vec::with_capacity(4);
            for corner_y in [candidate_bounds.min().y, candidate_bounds.max().y] {
                anchor_ys.push(anchor.y - corner_y - item_seed_clearance);
                anchor_ys.push(anchor.y - corner_y + item_seed_clearance);
            }

            for x in &anchor_xs {
                for y in bed_ys {
                    push_candidate(&mut candidates, bed, *x, y, angle_degrees);
                }
                for y in &anchor_ys {
                    push_candidate(&mut candidates, bed, *x, *y, angle_degrees);
                }
            }
            for x in bed_xs {
                for y in &anchor_ys {
                    push_candidate(&mut candidates, bed, x, *y, angle_degrees);
                }
            }
        }
    }

    // The search scans every candidate and keeps the minimum placement key, so
    // candidate ordering is not part of the result contract.
    candidates
}

fn push_circular_bed_seeds(
    candidates: &mut Vec<Candidate>,
    bed: &Bed,
    candidate_bounds: &Rect<f64>,
    angle_degrees: u16,
) {
    let center_x = bed.usable.center_x();
    let center_y = bed.usable.center_y();
    let candidate_center_x = (candidate_bounds.min().x + candidate_bounds.max().x) / 2.0;
    let candidate_center_y = (candidate_bounds.min().y + candidate_bounds.max().y) / 2.0;
    push_candidate(
        candidates,
        bed,
        center_x - candidate_center_x,
        center_y - candidate_center_y,
        angle_degrees,
    );

    let radius = bed.usable.width().min(bed.usable.height()) / 2.0;
    if !radius.is_finite() || radius <= 0.0 {
        return;
    }
    for index in 0..CIRCLE_BOUNDARY_SEED_COUNT {
        let angle = std::f64::consts::TAU * index as f64 / CIRCLE_BOUNDARY_SEED_COUNT as f64;
        let anchor = Coord {
            x: center_x + radius * angle.cos(),
            y: center_y + radius * angle.sin(),
        };
        for corner_x in [candidate_bounds.min().x, candidate_bounds.max().x] {
            push_candidate(
                candidates,
                bed,
                anchor.x - corner_x,
                center_y - candidate_center_y,
                angle_degrees,
            );
        }
        for corner_y in [candidate_bounds.min().y, candidate_bounds.max().y] {
            push_candidate(
                candidates,
                bed,
                center_x - candidate_center_x,
                anchor.y - corner_y,
                angle_degrees,
            );
        }
    }
}

fn push_candidate(candidates: &mut Vec<Candidate>, bed: &Bed, x: f64, y: f64, angle_degrees: u16) {
    let candidate = Candidate {
        x: quantize(x),
        y: quantize(y),
        angle_degrees,
    };
    if candidate.x.is_finite()
        && candidate.y.is_finite()
        && candidate.x >= 0.0
        && candidate.y >= 0.0
        && candidate.x <= bed.width
        && candidate.y <= bed.height
    {
        candidates.push(candidate);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::UsableRect;
    use geo::{LineString, Polygon};

    use super::super::geometry::indexed_placed_shape_from_parts;

    fn test_bed(width: f64, height: f64) -> Bed {
        Bed {
            width,
            height,
            usable: UsableRect {
                left: 0.0,
                bottom: 0.0,
                right: width,
                top: height,
            },
            shape: BedShape::Rectangle,
            keep_out_zones: vec![],
        }
    }

    #[test]
    fn generate_candidates_scales_linearly_with_anchor_count() {
        let placed = indexed_placed_shape_from_parts(
            &subdivided_rectangle(60.0, 40.0, 100),
            Placement {
                part_index: 0,
                x: 20.0,
                y: 20.0,
                rotation_degrees: 0,
            },
            0.0,
        )
        .unwrap();
        let candidate = subdivided_rectangle(10.0, 10.0, 1);
        let anchor_count = ring_anchors(&placed.footprint).len();

        let candidates =
            generate_candidates(&test_bed(150.0, 150.0), 0.0, &[placed], &candidate, 0.0, 0);

        assert_eq!(anchor_count, 400);
        assert!(
            candidates.len() <= anchor_count * 40 + 4,
            "generated {} candidates from {anchor_count} anchors",
            candidates.len()
        );
    }

    #[test]
    fn placement_can_improve_best_rejects_placements_that_cannot_improve_current_best() {
        let best = Placement {
            part_index: 0,
            x: 0.001,
            y: 0.001,
            rotation_degrees: 0,
        };
        let best_bounds = Rect::new(
            Coord { x: 0.001, y: 0.001 },
            Coord {
                x: 10.001,
                y: 10.001,
            },
        );
        let worse = Placement {
            part_index: 0,
            x: 3.0,
            y: 3.0,
            rotation_degrees: 0,
        };
        let worse_bounds = Rect::new(Coord { x: 3.0, y: 3.0 }, Coord { x: 13.0, y: 13.0 });

        assert!(!placement_can_improve_best(
            worse_bounds,
            worse,
            Some((best, best_bounds))
        ));
        assert!(placement_can_improve_best(worse_bounds, worse, None));
    }

    #[test]
    fn better_candidate_choice_prefers_lower_key() {
        let lower_key = CandidateChoice {
            placement: Placement {
                part_index: 0,
                x: 2.0,
                y: 1.0,
                rotation_degrees: 0,
            },
            bounds: Rect::new(Coord { x: 2.0, y: 1.0 }, Coord { x: 12.0, y: 11.0 }),
            candidate_index: 2,
        };
        let higher_key = CandidateChoice {
            placement: Placement {
                part_index: 0,
                x: 4.0,
                y: 4.0,
                rotation_degrees: 0,
            },
            bounds: Rect::new(Coord { x: 4.0, y: 4.0 }, Coord { x: 14.0, y: 14.0 }),
            candidate_index: 1,
        };

        assert_eq!(
            better_candidate_choice(lower_key, higher_key),
            lower_key,
            "placement key wins before generation index"
        );
    }

    #[test]
    fn better_candidate_choice_preserves_generation_order_for_equal_keys() {
        let earlier = CandidateChoice {
            placement: Placement {
                part_index: 0,
                x: 2.0,
                y: 1.0,
                rotation_degrees: 0,
            },
            bounds: Rect::new(Coord { x: 2.0, y: 1.0 }, Coord { x: 12.0, y: 11.0 }),
            candidate_index: 2,
        };
        let later = CandidateChoice {
            candidate_index: 4,
            ..earlier
        };

        assert_eq!(
            better_candidate_choice(later, earlier),
            earlier,
            "generation index breaks exact key ties deterministically"
        );
    }

    #[test]
    fn better_candidate_choice_uses_stable_candidate_index_for_equal_keys() {
        let placement = Placement {
            part_index: 0,
            x: 1.0,
            y: 1.0,
            rotation_degrees: 0,
        };
        let bounds = Rect::new(Coord { x: 1.0, y: 1.0 }, Coord { x: 2.0, y: 2.0 });

        let earlier = CandidateChoice {
            placement,
            bounds,
            candidate_index: 3,
        };
        let later = CandidateChoice {
            placement,
            bounds,
            candidate_index: 8,
        };

        assert_eq!(better_candidate_choice(later, earlier), earlier);
        assert_eq!(better_candidate_choice(earlier, later), earlier);
    }

    #[test]
    fn candidate_profile_bounds_match_transformed_bounds() {
        let shape = MultiPolygon(vec![rectangle(2.0, 3.0, 10.0, 4.0)]);
        for angle_degrees in [0, 90, 180, 270] {
            let profile = CandidateProfile::new(&shape, angle_degrees, None).unwrap();
            let placement = Placement {
                part_index: 0,
                x: 7.25,
                y: 11.5,
                rotation_degrees: angle_degrees,
            };
            let transformed = transform(&shape, placement);
            let transformed_bounds = transformed.bounding_rect().unwrap();
            let analytic_bounds = profile.bounds_at(placement.x, placement.y);

            assert_close(analytic_bounds.min().x, transformed_bounds.min().x);
            assert_close(analytic_bounds.min().y, transformed_bounds.min().y);
            assert_close(analytic_bounds.max().x, transformed_bounds.max().x);
            assert_close(analytic_bounds.max().y, transformed_bounds.max().y);
        }
    }

    fn rectangle(x: f64, y: f64, width: f64, height: f64) -> Polygon<f64> {
        Polygon::new(
            LineString::new(vec![
                Coord { x, y },
                Coord { x: x + width, y },
                Coord {
                    x: x + width,
                    y: y + height,
                },
                Coord { x, y: y + height },
                Coord { x, y },
            ]),
            vec![],
        )
    }

    fn assert_close(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < 0.000_001,
            "expected {actual} to be close to {expected}",
        );
    }

    fn subdivided_rectangle(
        width: f64,
        height: f64,
        segments_per_side: usize,
    ) -> MultiPolygon<f64> {
        let mut coords = Vec::new();
        for index in 0..segments_per_side {
            coords.push(Coord {
                x: width * index as f64 / segments_per_side as f64,
                y: 0.0,
            });
        }
        for index in 0..segments_per_side {
            coords.push(Coord {
                x: width,
                y: height * index as f64 / segments_per_side as f64,
            });
        }
        for index in (0..segments_per_side).rev() {
            coords.push(Coord {
                x: width * index as f64 / segments_per_side as f64,
                y: height,
            });
        }
        for index in (0..segments_per_side).rev() {
            coords.push(Coord {
                x: 0.0,
                y: height * index as f64 / segments_per_side as f64,
            });
        }
        coords.push(coords[0]);

        MultiPolygon(vec![Polygon::new(LineString::new(coords), vec![])])
    }
}
