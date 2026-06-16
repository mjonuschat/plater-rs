use std::cmp::Ordering;

use geo::{
    BoundingRect, Coord, Distance, Euclidean, Intersects, LineString, MultiPolygon, Polygon, Rect,
};

use crate::footprint::{
    CANDIDATE_QUANTIZATION_STEP, GEOMETRY_CLEARANCE_EPSILON, open_ring_coords, quantize,
};
use crate::{
    PackError, PackProgress, PackablePart, Placement, PlacementRotationStep, Plate, PrinterProfile,
};

const AREA_CAPACITY_EPSILON: f64 = 0.000_001;

#[derive(Debug, Clone, Copy)]
struct Bed {
    width: f64,
    height: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Candidate {
    x: f64,
    y: f64,
    angle_degrees: u16,
}

impl Eq for Candidate {}

impl PartialOrd for Candidate {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Candidate {
    fn cmp(&self, other: &Self) -> Ordering {
        self.y
            .total_cmp(&other.y)
            .then_with(|| self.x.total_cmp(&other.x))
            .then_with(|| self.angle_degrees.cmp(&other.angle_degrees))
    }
}

#[derive(Debug, Clone)]
struct PlacedShape {
    footprint: MultiPolygon<f64>,
    placement: Placement,
    simplification_tolerance: f64,
}

#[derive(Debug, Clone)]
struct IndexedPlacedShape {
    footprint: MultiPolygon<f64>,
    bounds: Rect<f64>,
    aabb_is_exact: bool,
    simplification_tolerance: f64,
}

#[derive(Debug, Clone, PartialEq)]
enum AabbPrefilter {
    Reject,
    Clear(MultiPolygon<f64>),
    NeedsExact(MultiPolygon<f64>),
}

/// Packs requested part instances onto deterministic one-or-more plates.
pub fn nest_parts(
    printer: &PrinterProfile,
    spacing: f64,
    rotation_step: PlacementRotationStep,
    parts: &[PackablePart],
    instances: &[usize],
) -> Result<Vec<Plate>, PackError> {
    nest_parts_with_progress(printer, spacing, rotation_step, parts, instances, &|_| {})
}

/// Packs requested part instances and reports per-instance placement progress.
pub fn nest_parts_with_progress(
    printer: &PrinterProfile,
    spacing: f64,
    rotation_step: PlacementRotationStep,
    parts: &[PackablePart],
    instances: &[usize],
    progress: &(dyn Fn(PackProgress) + Sync),
) -> Result<Vec<Plate>, PackError> {
    let bed = Bed {
        width: printer.bed.x,
        height: printer.bed.y,
    };
    let mut ordered = instances.to_vec();
    ordered.sort_by(|left, right| compare_instances(parts, *left, *right));
    let total_instances = ordered.len();

    let mut plates: Vec<Plate> = Vec::new();
    for (instance_index, part_index) in ordered.into_iter().enumerate() {
        progress(PackProgress::PlacementStarted {
            current: instance_index + 1,
            total: total_instances,
            display_name: parts[part_index].display_name.clone(),
        });

        let mut selected = None;
        for plate in &plates {
            if !plate_has_area_capacity(plate, parts, part_index, bed) {
                continue;
            }
            if let Some(placement) =
                best_placement_on_plate(plate, bed, spacing, rotation_step, parts, part_index)
            {
                selected = Some((plate.index, placement));
                break;
            }
        }

        if let Some((plate_index, placement)) = selected {
            let plate = plates
                .iter_mut()
                .find(|plate| plate.index == plate_index)
                .expect("selected plate must still exist");
            plate.placements.push(placement);
            plate.utilization = utilization(plate, parts, printer);
            continue;
        }

        let mut plate = Plate {
            index: plates.len() + 1,
            placements: Vec::new(),
            utilization: 0.0,
        };
        let placement =
            best_placement_on_plate(&plate, bed, spacing, rotation_step, parts, part_index)
                .ok_or_else(|| PackError::PartDoesNotFit {
                    part: parts[part_index].display_name.clone(),
                })?;
        plate.placements.push(placement);
        plate.utilization = utilization(&plate, parts, printer);
        plates.push(plate);
    }

    Ok(plates)
}

fn compare_instances(parts: &[PackablePart], left: usize, right: usize) -> Ordering {
    let left_part = &parts[left];
    let right_part = &parts[right];
    right_part
        .footprint
        .area
        .total_cmp(&left_part.footprint.area)
        .then_with(|| left_part.display_name.cmp(&right_part.display_name))
        .then_with(|| left_part.source.cmp(&right_part.source))
}

fn best_placement_on_plate(
    plate: &Plate,
    bed: Bed,
    spacing: f64,
    rotation_step: PlacementRotationStep,
    parts: &[PackablePart],
    part_index: usize,
) -> Option<Placement> {
    let placed_shapes = placed_shapes(plate, parts);
    let indexed_placed = index_placed_shapes(&placed_shapes);
    let candidate_shape = &parts[part_index].footprint.occupied;
    let candidate_tolerance = parts[part_index].footprint.simplification_tolerance;
    let mut best: Option<(Placement, Rect<f64>)> = None;

    for angle_degrees in rotation_step.angles() {
        let candidates = generate_candidates(
            bed,
            spacing,
            &placed_shapes,
            candidate_shape,
            candidate_tolerance,
            angle_degrees,
        );
        for candidate in candidates {
            let placement = Placement {
                part_index,
                x: candidate.x,
                y: candidate.y,
                rotation_degrees: candidate.angle_degrees,
            };
            let transformed = transform(candidate_shape, placement);
            let Some(bounds) = transformed.bounding_rect() else {
                continue;
            };
            if !placement_can_improve_best(bounds, placement, best) {
                continue;
            }

            let feasible = match aabb_prefilter(
                bed,
                spacing,
                candidate_tolerance,
                &indexed_placed,
                transformed,
                bounds,
            ) {
                AabbPrefilter::Reject => false,
                AabbPrefilter::Clear(_) => true,
                AabbPrefilter::NeedsExact(transformed) => exact_feasible_transformed(
                    bed,
                    spacing,
                    candidate_tolerance,
                    &indexed_placed,
                    &transformed,
                ),
            };
            if !feasible {
                continue;
            }

            if best.as_ref().is_none_or(|(current, current_bounds)| {
                compare_placement_key(bounds, placement, *current_bounds, *current)
                    == Ordering::Less
            }) {
                best = Some((placement, bounds));
            }
        }
    }

    best.map(|(placement, _)| placement)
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

fn placed_shapes(plate: &Plate, parts: &[PackablePart]) -> Vec<PlacedShape> {
    plate
        .placements
        .iter()
        .map(|placement| PlacedShape {
            footprint: parts[placement.part_index].footprint.occupied.clone(),
            placement: *placement,
            simplification_tolerance: parts[placement.part_index]
                .footprint
                .simplification_tolerance,
        })
        .collect()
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

fn index_placed_shapes(placed: &[PlacedShape]) -> Vec<IndexedPlacedShape> {
    placed
        .iter()
        .filter_map(|placed| {
            let footprint = transform(&placed.footprint, placed.placement);
            let bounds = footprint.bounding_rect()?;
            let aabb_is_exact = footprint_matches_bounds(&footprint, bounds);
            Some(IndexedPlacedShape {
                footprint,
                bounds,
                aabb_is_exact,
                simplification_tolerance: placed.simplification_tolerance,
            })
        })
        .collect()
}

fn aabb_prefilter(
    bed: Bed,
    spacing: f64,
    candidate_tolerance: f64,
    placed: &[IndexedPlacedShape],
    transformed: MultiPolygon<f64>,
    candidate_bounds: Rect<f64>,
) -> AabbPrefilter {
    let bed_clearance = required_bed_clearance(spacing, candidate_tolerance);
    if !inside_bed_with_clearance(bed, &transformed, bed_clearance) {
        return AabbPrefilter::Reject;
    }

    let overlapping: Vec<&IndexedPlacedShape> = placed
        .iter()
        .filter(|existing| {
            let clearance = required_item_clearance(
                spacing,
                candidate_tolerance,
                existing.simplification_tolerance,
            );
            !aabb_clear(candidate_bounds, existing.bounds, clearance)
        })
        .collect();
    let candidate_aabb_is_exact = footprint_matches_bounds(&transformed, candidate_bounds);
    if overlapping.is_empty()
        || (candidate_aabb_is_exact
            && overlapping.iter().all(|existing| {
                let clearance = required_item_clearance(
                    spacing,
                    candidate_tolerance,
                    existing.simplification_tolerance,
                );
                existing.aabb_is_exact
                    && rectangle_distance(candidate_bounds, existing.bounds) > clearance
            }))
    {
        AabbPrefilter::Clear(transformed)
    } else if candidate_aabb_is_exact
        && overlapping.iter().any(|existing| {
            let clearance = required_item_clearance(
                spacing,
                candidate_tolerance,
                existing.simplification_tolerance,
            );
            existing.aabb_is_exact
                && rectangle_distance(candidate_bounds, existing.bounds) <= clearance
        })
    {
        AabbPrefilter::Reject
    } else {
        AabbPrefilter::NeedsExact(transformed)
    }
}

fn aabb_clear(left: Rect<f64>, right: Rect<f64>, clearance: f64) -> bool {
    left.max().x + clearance < right.min().x
        || right.max().x + clearance < left.min().x
        || left.max().y + clearance < right.min().y
        || right.max().y + clearance < left.min().y
}

fn rectangle_distance(left: Rect<f64>, right: Rect<f64>) -> f64 {
    let x_gap = if left.max().x < right.min().x {
        right.min().x - left.max().x
    } else if right.max().x < left.min().x {
        left.min().x - right.max().x
    } else {
        0.0
    };
    let y_gap = if left.max().y < right.min().y {
        right.min().y - left.max().y
    } else if right.max().y < left.min().y {
        left.min().y - right.max().y
    } else {
        0.0
    };

    x_gap.hypot(y_gap)
}

fn generate_candidates(
    bed: Bed,
    spacing: f64,
    placed: &[PlacedShape],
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
        bed_seed_clearance - candidate_bounds.min().x,
        bed.width - bed_seed_clearance - candidate_bounds.max().x,
    ];
    let bed_ys = [
        bed_seed_clearance - candidate_bounds.min().y,
        bed.height - bed_seed_clearance - candidate_bounds.max().y,
    ];

    let mut candidates = Vec::new();
    for x in bed_xs {
        for y in bed_ys {
            push_candidate(&mut candidates, bed, x, y, angle_degrees);
        }
    }

    for placed_shape in placed {
        let placed = transform(&placed_shape.footprint, placed_shape.placement);
        let item_seed_clearance = required_item_clearance(
            spacing,
            candidate_tolerance,
            placed_shape.simplification_tolerance,
        ) + CANDIDATE_QUANTIZATION_STEP;
        for anchor in ring_anchors(&placed) {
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

    candidates.sort();
    candidates.dedup();
    candidates
}

fn push_candidate(candidates: &mut Vec<Candidate>, bed: Bed, x: f64, y: f64, angle_degrees: u16) {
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

fn exact_feasible_transformed(
    bed: Bed,
    spacing: f64,
    candidate_tolerance: f64,
    placed: &[IndexedPlacedShape],
    transformed: &MultiPolygon<f64>,
) -> bool {
    if !spacing.is_finite() || spacing < 0.0 {
        return false;
    }

    let bed_clearance = required_bed_clearance(spacing, candidate_tolerance);
    if !inside_bed_with_clearance(bed, transformed, bed_clearance) {
        return false;
    }
    let Some(candidate_bounds) = transformed.bounding_rect() else {
        return false;
    };

    placed
        .iter()
        .filter(|existing| {
            let clearance = required_item_clearance(
                spacing,
                candidate_tolerance,
                existing.simplification_tolerance,
            );
            !aabb_clear(candidate_bounds, existing.bounds, clearance)
        })
        .all(|existing| {
            let clearance = required_item_clearance(
                spacing,
                candidate_tolerance,
                existing.simplification_tolerance,
            );
            clear_of(transformed, &existing.footprint, clearance)
        })
}

fn clear_of(left: &MultiPolygon<f64>, right: &MultiPolygon<f64>, clearance: f64) -> bool {
    if left.intersects(right) {
        return false;
    }
    multi_polygon_distance(left, right) > clearance
}

fn multi_polygon_distance(left: &MultiPolygon<f64>, right: &MultiPolygon<f64>) -> f64 {
    left.0
        .iter()
        .flat_map(|left_polygon| {
            right
                .0
                .iter()
                .map(move |right_polygon| Euclidean.distance(left_polygon, right_polygon))
        })
        .fold(f64::INFINITY, f64::min)
}

fn inside_bed_with_clearance(bed: Bed, shape: &MultiPolygon<f64>, clearance: f64) -> bool {
    let Some(bounds) = shape.bounding_rect() else {
        return false;
    };
    bounds.min().x > clearance
        && bounds.min().y > clearance
        && bounds.max().x < bed.width - clearance
        && bounds.max().y < bed.height - clearance
}

fn footprint_matches_bounds(shape: &MultiPolygon<f64>, bounds: Rect<f64>) -> bool {
    if shape.0.len() != 1 {
        return false;
    }
    let polygon = &shape.0[0];
    if !polygon.interiors().is_empty() {
        return false;
    }

    let mut coords = open_ring_coords(polygon.exterior());
    coords.sort_by(|left, right| {
        left.x
            .total_cmp(&right.x)
            .then_with(|| left.y.total_cmp(&right.y))
    });
    coords.dedup_by(|left, right| approx_eq(left.x, right.x) && approx_eq(left.y, right.y));

    let expected = [
        Coord {
            x: bounds.min().x,
            y: bounds.min().y,
        },
        Coord {
            x: bounds.min().x,
            y: bounds.max().y,
        },
        Coord {
            x: bounds.max().x,
            y: bounds.min().y,
        },
        Coord {
            x: bounds.max().x,
            y: bounds.max().y,
        },
    ];

    coords.len() == expected.len()
        && coords.iter().zip(expected).all(|(actual, expected)| {
            approx_eq(actual.x, expected.x) && approx_eq(actual.y, expected.y)
        })
}

fn approx_eq(left: f64, right: f64) -> bool {
    (left - right).abs() <= CANDIDATE_QUANTIZATION_STEP
}

fn ring_anchors(shape: &MultiPolygon<f64>) -> Vec<Coord<f64>> {
    let mut anchors = Vec::new();
    for polygon in &shape.0 {
        anchors.extend(open_ring_coords(polygon.exterior()));
        for ring in polygon.interiors() {
            anchors.extend(open_ring_coords(ring));
        }
    }
    anchors
}

fn transform(shape: &MultiPolygon<f64>, placement: Placement) -> MultiPolygon<f64> {
    let rotated = MultiPolygon(
        shape
            .0
            .iter()
            .map(|polygon| {
                Polygon::new(
                    rotate_ring(polygon.exterior(), placement.rotation_degrees),
                    polygon
                        .interiors()
                        .iter()
                        .map(|ring| rotate_ring(ring, placement.rotation_degrees))
                        .collect(),
                )
            })
            .collect(),
    );

    let Some(rotated_bounds) = rotated.bounding_rect() else {
        return rotated;
    };
    let dx = placement.x - rotated_bounds.min().x;
    let dy = placement.y - rotated_bounds.min().y;

    MultiPolygon(
        rotated
            .0
            .iter()
            .map(|polygon| {
                Polygon::new(
                    translate_ring(polygon.exterior(), dx, dy),
                    polygon
                        .interiors()
                        .iter()
                        .map(|ring| translate_ring(ring, dx, dy))
                        .collect(),
                )
            })
            .collect(),
    )
}

fn rotate_ring(ring: &LineString<f64>, angle_degrees: u16) -> LineString<f64> {
    let angle = (angle_degrees as f64).to_radians();
    let (sin, cos) = angle.sin_cos();
    LineString::new(
        ring.0
            .iter()
            .map(|coord| Coord {
                x: coord.x * cos - coord.y * sin,
                y: coord.x * sin + coord.y * cos,
            })
            .collect(),
    )
}

fn translate_ring(ring: &LineString<f64>, dx: f64, dy: f64) -> LineString<f64> {
    LineString::new(
        ring.0
            .iter()
            .map(|coord| Coord {
                x: coord.x + dx,
                y: coord.y + dy,
            })
            .collect(),
    )
}

fn required_bed_clearance(spacing: f64, simplification_tolerance: f64) -> f64 {
    required_clearance(spacing) + simplification_tolerance
}

fn required_item_clearance(
    spacing: f64,
    left_simplification_tolerance: f64,
    right_simplification_tolerance: f64,
) -> f64 {
    required_clearance(spacing) + left_simplification_tolerance + right_simplification_tolerance
}

fn required_clearance(spacing: f64) -> f64 {
    spacing + GEOMETRY_CLEARANCE_EPSILON
}

fn plate_has_area_capacity(
    plate: &Plate,
    parts: &[PackablePart],
    part_index: usize,
    bed: Bed,
) -> bool {
    let used = plate_used_area(plate, parts);
    let next = parts[part_index].footprint.area;
    used + next <= bed.width * bed.height + AREA_CAPACITY_EPSILON
}

fn utilization(plate: &Plate, parts: &[PackablePart], printer: &PrinterProfile) -> f64 {
    plate_used_area(plate, parts) / (printer.bed.x * printer.bed.y)
}

fn plate_used_area(plate: &Plate, parts: &[PackablePart]) -> f64 {
    plate
        .placements
        .iter()
        .map(|placement| parts[placement.part_index].footprint.area)
        .sum::<f64>()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn candidate_generation_scales_linearly_with_anchor_count() {
        let placed = PlacedShape {
            footprint: subdivided_rectangle(60.0, 40.0, 100),
            placement: Placement {
                part_index: 0,
                x: 20.0,
                y: 20.0,
                rotation_degrees: 0,
            },
            simplification_tolerance: 0.0,
        };
        let candidate = subdivided_rectangle(10.0, 10.0, 1);
        let anchor_count = ring_anchors(&transform(&placed.footprint, placed.placement)).len();

        let candidates = generate_candidates(
            Bed {
                width: 150.0,
                height: 150.0,
            },
            0.0,
            &[placed],
            &candidate,
            0.0,
            0,
        );

        assert_eq!(anchor_count, 400);
        assert!(
            candidates.len() <= anchor_count * 40 + 4,
            "generated {} candidates from {anchor_count} anchors",
            candidates.len()
        );
    }

    #[test]
    fn candidate_key_rejects_placements_that_cannot_improve_current_best() {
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
    fn area_capacity_gate_rejects_only_provably_full_plate() {
        let parts = vec![
            part_with_area("placed", 60.0),
            part_with_area("exact-fill", 40.0),
            part_with_area("too-much", 40.001),
        ];
        let plate = Plate {
            index: 1,
            placements: vec![Placement {
                part_index: 0,
                x: 0.0,
                y: 0.0,
                rotation_degrees: 0,
            }],
            utilization: 0.6,
        };
        let bed = Bed {
            width: 10.0,
            height: 10.0,
        };

        assert!(plate_has_area_capacity(&plate, &parts, 1, bed));
        assert!(!plate_has_area_capacity(&plate, &parts, 2, bed));
    }

    fn part_with_area(name: &str, area: f64) -> PackablePart {
        PackablePart {
            display_name: name.to_owned(),
            source: crate::PartSource::Path(format!("{name}.stl").into()),
            mesh: crate::Mesh { triangles: vec![] },
            footprint: crate::Footprint {
                occupied: MultiPolygon(vec![]),
                area,
                island_count: 0,
                canonical_fingerprint: name.to_owned(),
                simplification_tolerance: 0.0,
            },
        }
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
