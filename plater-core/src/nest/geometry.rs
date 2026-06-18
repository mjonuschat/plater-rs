use geo::{
    BoundingRect, Contains, Coord, Distance, Euclidean, Intersects, LineString, MultiPolygon,
    Polygon, Rect,
};

use crate::footprint::{CANDIDATE_QUANTIZATION_STEP, GEOMETRY_CLEARANCE_EPSILON, open_ring_coords};
use crate::{BedShape, KeepOutZone, PackablePart, Placement, Plate, PrinterProfile, UsableRect};

pub(super) const AREA_CAPACITY_EPSILON: f64 = 0.000_001;
pub(super) const CIRCLE_RADIAL_LOSS_TARGET: f64 = 0.25;
pub(super) const CIRCLE_MIN_SEGMENTS: usize = 64;
pub(super) const CIRCLE_BOUNDARY_SEED_COUNT: usize = 16;

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Bed {
    pub(super) width: f64,
    pub(super) height: f64,
    pub(super) usable: UsableRect,
    pub(super) shape: BedShape,
    pub(super) keep_out_zones: Vec<KeepOutZone>,
}

#[derive(Debug, Clone)]
pub(super) struct IndexedPlacedShape {
    pub(super) footprint: MultiPolygon<f64>,
    pub(super) bounds: Rect<f64>,
    pub(super) aabb_is_exact: bool,
    pub(super) simplification_tolerance: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum BoundsPrefilter {
    Reject,
    Clear,
    NeedsExact,
}

pub(super) fn keep_out_polygon(zone: KeepOutZone) -> Polygon<f64> {
    Polygon::new(
        LineString::new(vec![
            Coord {
                x: zone.left,
                y: zone.bottom,
            },
            Coord {
                x: zone.right,
                y: zone.bottom,
            },
            Coord {
                x: zone.right,
                y: zone.top,
            },
            Coord {
                x: zone.left,
                y: zone.top,
            },
            Coord {
                x: zone.left,
                y: zone.bottom,
            },
        ]),
        vec![],
    )
}

pub(super) fn keep_out_shape(zone: KeepOutZone) -> MultiPolygon<f64> {
    MultiPolygon(vec![keep_out_polygon(zone)])
}

pub(super) fn indexed_keep_out_shapes(bed: &Bed) -> Vec<IndexedPlacedShape> {
    bed.keep_out_zones
        .iter()
        .filter_map(|zone| {
            let footprint = keep_out_shape(*zone);
            let bounds = footprint.bounding_rect()?;
            Some(IndexedPlacedShape {
                footprint,
                bounds,
                aabb_is_exact: true,
                simplification_tolerance: 0.0,
            })
        })
        .collect()
}

pub(super) fn indexed_placed_shape(
    part: &PackablePart,
    placement: Placement,
) -> Option<IndexedPlacedShape> {
    indexed_placed_shape_from_parts(
        &part.footprint.occupied,
        placement,
        part.footprint.simplification_tolerance,
    )
}

pub(super) fn indexed_placed_shape_from_parts(
    footprint: &MultiPolygon<f64>,
    placement: Placement,
    simplification_tolerance: f64,
) -> Option<IndexedPlacedShape> {
    let footprint = transform(footprint, placement);
    let bounds = footprint.bounding_rect()?;
    let aabb_is_exact = footprint_matches_bounds(&footprint, bounds);
    Some(IndexedPlacedShape {
        footprint,
        bounds,
        aabb_is_exact,
        simplification_tolerance,
    })
}

pub(super) fn bounds_prefilter(
    bed: &Bed,
    spacing: f64,
    candidate_tolerance: f64,
    placed: &[IndexedPlacedShape],
    candidate_bounds: Rect<f64>,
    candidate_aabb_is_exact: bool,
) -> BoundsPrefilter {
    let bed_clearance = required_bed_clearance(spacing, candidate_tolerance);
    if !bounds_inside_bed_with_clearance(bed, candidate_bounds, bed_clearance) {
        return BoundsPrefilter::Reject;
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
    if overlapping.is_empty() {
        return if bed_is_rectangular(bed) {
            BoundsPrefilter::Clear
        } else {
            BoundsPrefilter::NeedsExact
        };
    }

    if bed_is_rectangular(bed)
        && candidate_aabb_is_exact
        && overlapping.iter().all(|existing| {
            let clearance = required_item_clearance(
                spacing,
                candidate_tolerance,
                existing.simplification_tolerance,
            );
            existing.aabb_is_exact
                && rectangle_distance(candidate_bounds, existing.bounds) > clearance
        })
    {
        BoundsPrefilter::Clear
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
        BoundsPrefilter::Reject
    } else {
        BoundsPrefilter::NeedsExact
    }
}

pub(super) fn bounds_inside_bed_with_clearance(
    bed: &Bed,
    bounds: Rect<f64>,
    clearance: f64,
) -> bool {
    bounds.min().x > bed.usable.left + clearance
        && bounds.min().y > bed.usable.bottom + clearance
        && bounds.max().x < bed.usable.right - clearance
        && bounds.max().y < bed.usable.top - clearance
}

pub(super) fn aabb_clear(left: Rect<f64>, right: Rect<f64>, clearance: f64) -> bool {
    left.max().x + clearance < right.min().x
        || right.max().x + clearance < left.min().x
        || left.max().y + clearance < right.min().y
        || right.max().y + clearance < left.min().y
}

pub(super) fn rectangle_distance(left: Rect<f64>, right: Rect<f64>) -> f64 {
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

pub(super) fn circle_segments(radius: f64) -> usize {
    if !radius.is_finite() || radius <= 0.0 {
        return CIRCLE_MIN_SEGMENTS;
    }
    let ratio = (1.0 - CIRCLE_RADIAL_LOSS_TARGET / radius).clamp(-1.0, 1.0);
    let angle = ratio.acos();
    if angle <= 0.0 || !angle.is_finite() {
        CIRCLE_MIN_SEGMENTS
    } else {
        CIRCLE_MIN_SEGMENTS.max((std::f64::consts::PI / angle).ceil() as usize)
    }
}

pub(super) fn circle_polygon(
    center_x: f64,
    center_y: f64,
    radius: f64,
) -> Option<MultiPolygon<f64>> {
    if !center_x.is_finite() || !center_y.is_finite() || !radius.is_finite() || radius <= 0.0 {
        return None;
    }
    let segments = circle_segments(radius);
    let mut coords = Vec::with_capacity(segments + 1);
    for index in 0..segments {
        let angle = std::f64::consts::TAU * index as f64 / segments as f64;
        coords.push(Coord {
            x: center_x + radius * angle.cos(),
            y: center_y + radius * angle.sin(),
        });
    }
    coords.push(coords[0]);
    Some(MultiPolygon(vec![Polygon::new(
        LineString::new(coords),
        vec![],
    )]))
}

pub(super) fn circular_inner_bed(bed: &Bed, clearance: f64) -> Option<MultiPolygon<f64>> {
    let BedShape::Circle { .. } = bed.shape else {
        return None;
    };
    let center_x = bed.usable.center_x();
    let center_y = bed.usable.center_y();
    let radius = bed.usable.width().min(bed.usable.height()) / 2.0 - clearance;
    circle_polygon(center_x, center_y, radius)
}

pub(super) fn bed_is_rectangular(bed: &Bed) -> bool {
    matches!(bed.shape, BedShape::Rectangle)
}

pub(super) fn exact_feasible_transformed(
    bed: &Bed,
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

pub(super) fn clear_of(
    left: &MultiPolygon<f64>,
    right: &MultiPolygon<f64>,
    clearance: f64,
) -> bool {
    if left.intersects(right) {
        return false;
    }
    multi_polygon_distance(left, right) > clearance
}

pub(super) fn multi_polygon_distance(left: &MultiPolygon<f64>, right: &MultiPolygon<f64>) -> f64 {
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

pub(super) fn inside_bed_with_clearance(
    bed: &Bed,
    shape: &MultiPolygon<f64>,
    clearance: f64,
) -> bool {
    let Some(bounds) = shape.bounding_rect() else {
        return false;
    };
    if !bounds_inside_bed_with_clearance(bed, bounds, clearance) {
        return false;
    }
    if matches!(bed.shape, BedShape::Circle { .. }) {
        let Some(inner) = circular_inner_bed(bed, clearance) else {
            return false;
        };
        let Some(circle) = inner.0.first() else {
            return false;
        };
        return shape.0.iter().all(|polygon| circle.contains(polygon));
    }
    true
}

pub(super) fn footprint_matches_bounds(shape: &MultiPolygon<f64>, bounds: Rect<f64>) -> bool {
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

pub(super) fn approx_eq(left: f64, right: f64) -> bool {
    (left - right).abs() <= CANDIDATE_QUANTIZATION_STEP
}

pub(super) fn ring_anchors(shape: &MultiPolygon<f64>) -> Vec<Coord<f64>> {
    let mut anchors = Vec::new();
    for polygon in &shape.0 {
        anchors.extend(open_ring_coords(polygon.exterior()));
        for ring in polygon.interiors() {
            anchors.extend(open_ring_coords(ring));
        }
    }
    anchors
}

pub(super) fn transform(shape: &MultiPolygon<f64>, placement: Placement) -> MultiPolygon<f64> {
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

pub(super) fn rotate_ring(ring: &LineString<f64>, angle_degrees: u16) -> LineString<f64> {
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

pub(super) fn translate_ring(ring: &LineString<f64>, dx: f64, dy: f64) -> LineString<f64> {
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

pub(super) fn required_bed_clearance(spacing: f64, simplification_tolerance: f64) -> f64 {
    required_clearance(spacing) + simplification_tolerance
}

pub(super) fn required_item_clearance(
    spacing: f64,
    left_simplification_tolerance: f64,
    right_simplification_tolerance: f64,
) -> f64 {
    required_clearance(spacing) + left_simplification_tolerance + right_simplification_tolerance
}

pub(super) fn required_clearance(spacing: f64) -> f64 {
    spacing + GEOMETRY_CLEARANCE_EPSILON
}

pub(super) fn plate_has_area_capacity(
    plate: &Plate,
    parts: &[PackablePart],
    part_index: usize,
    bed: &Bed,
) -> bool {
    let used = plate_used_area(plate, parts);
    let next = parts[part_index].footprint.area;
    used + next <= bed.usable.area() + AREA_CAPACITY_EPSILON
}

pub(super) fn utilization(plate: &Plate, parts: &[PackablePart], printer: &PrinterProfile) -> f64 {
    plate_used_area(plate, parts) / (printer.bed.x * printer.bed.y)
}

pub(super) fn plate_used_area(plate: &Plate, parts: &[PackablePart]) -> f64 {
    plate
        .placements
        .iter()
        .map(|placement| parts[placement.part_index].footprint.area)
        .sum::<f64>()
}

#[cfg(test)]
mod tests {
    use geo::{Coord, LineString, MultiPolygon, Polygon};

    use super::*;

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
    fn circle_segment_count_respects_radial_loss_target() {
        let radius = 300.0;
        let segments = circle_segments(radius);
        let radial_loss = radius * (1.0 - (std::f64::consts::PI / segments as f64).cos());

        assert!(segments >= CIRCLE_MIN_SEGMENTS);
        assert!(
            radial_loss <= CIRCLE_RADIAL_LOSS_TARGET,
            "radial loss {radial_loss} exceeded target {CIRCLE_RADIAL_LOSS_TARGET}"
        );
    }

    #[test]
    fn keep_out_anchor_shapes_use_full_bed_coordinates() {
        let mut bed = test_bed(60.0, 60.0);
        bed.keep_out_zones = vec![KeepOutZone {
            left: 20.0,
            bottom: 15.0,
            right: 30.0,
            top: 25.0,
        }];

        let anchor_shapes = indexed_keep_out_shapes(&bed);
        let bounds = anchor_shapes[0].bounds;

        assert!(approx_eq(bounds.min().x, 20.0));
        assert!(approx_eq(bounds.min().y, 15.0));
        assert!(approx_eq(bounds.max().x, 30.0));
        assert!(approx_eq(bounds.max().y, 25.0));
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
        let bed = test_bed(10.0, 10.0);

        assert!(plate_has_area_capacity(&plate, &parts, 1, &bed));
        assert!(!plate_has_area_capacity(&plate, &parts, 2, &bed));
    }

    #[test]
    fn circular_bed_containment_rejects_square_corner_fit() {
        let bed = Bed {
            width: 100.0,
            height: 100.0,
            usable: UsableRect {
                left: 0.0,
                bottom: 0.0,
                right: 100.0,
                top: 100.0,
            },
            shape: BedShape::Circle { diameter: 100.0 },
            keep_out_zones: vec![],
        };
        let centered = MultiPolygon(vec![rectangle(45.0, 45.0, 10.0, 10.0)]);
        let square_corner = MultiPolygon(vec![rectangle(1.0, 1.0, 10.0, 10.0)]);

        assert!(inside_bed_with_clearance(&bed, &centered, 0.0));
        assert!(bounds_inside_bed_with_clearance(
            &bed,
            square_corner.bounding_rect().unwrap(),
            0.0
        ));
        assert!(!inside_bed_with_clearance(&bed, &square_corner, 0.0));
    }

    #[test]
    fn clearance_rejects_contact_overlap_and_insufficient_gap() {
        let placed = MultiPolygon(vec![rectangle(0.0, 0.0, 10.0, 10.0)]);
        let exact_contact = MultiPolygon(vec![rectangle(10.0, 0.0, 5.0, 5.0)]);
        let overlapping = MultiPolygon(vec![rectangle(9.0, 0.0, 5.0, 5.0)]);
        let one_mm_gap = MultiPolygon(vec![rectangle(11.0, 0.0, 5.0, 5.0)]);
        let two_mm_gap = MultiPolygon(vec![rectangle(12.0, 0.0, 5.0, 5.0)]);

        assert!(!clear_of(&placed, &exact_contact, 0.0));
        assert!(!clear_of(&placed, &overlapping, 0.0));
        assert!(approx_eq(multi_polygon_distance(&placed, &one_mm_gap), 1.0));
        assert!(!clear_of(&placed, &one_mm_gap, 1.0));
        assert!(clear_of(&placed, &two_mm_gap, 1.0));
    }

    #[test]
    fn hole_aware_distance_allows_geometry_inside_open_hole() {
        let frame = MultiPolygon(vec![frame_with_hole()]);
        let inside_hole = MultiPolygon(vec![rectangle(12.0, 12.0, 6.0, 6.0)]);
        let crossing_hole_wall = MultiPolygon(vec![rectangle(9.0, 12.0, 6.0, 6.0)]);

        assert!(approx_eq(multi_polygon_distance(&frame, &inside_hole), 2.0));
        assert!(clear_of(&frame, &inside_hole, 1.0));
        assert!(!clear_of(&frame, &crossing_hole_wall, 0.0));
    }

    #[test]
    fn exact_feasible_transformed_checks_bed_and_existing_geometry() {
        let bed = test_bed(40.0, 40.0);
        let frame = indexed_placed_shape_from_parts(
            &MultiPolygon(vec![frame_with_hole()]),
            Placement {
                part_index: 0,
                x: 5.0,
                y: 5.0,
                rotation_degrees: 0,
            },
            0.0,
        )
        .unwrap();
        let inside_hole = MultiPolygon(vec![rectangle(17.0, 17.0, 6.0, 6.0)]);
        let overlapping_frame = MultiPolygon(vec![rectangle(14.0, 17.0, 6.0, 6.0)]);
        let outside_bed = MultiPolygon(vec![rectangle(35.0, 35.0, 10.0, 10.0)]);

        assert!(exact_feasible_transformed(
            &bed,
            1.0,
            0.0,
            std::slice::from_ref(&frame),
            &inside_hole
        ));
        assert!(!exact_feasible_transformed(
            &bed,
            0.0,
            0.0,
            std::slice::from_ref(&frame),
            &overlapping_frame
        ));
        assert!(!exact_feasible_transformed(
            &bed,
            0.0,
            0.0,
            &[frame],
            &outside_bed
        ));
    }

    fn part_with_area(name: &str, area: f64) -> PackablePart {
        PackablePart {
            display_name: name.to_owned(),
            source: crate::PartSource::Path(format!("{name}.stl").into()),
            transform: crate::ModelTransform::default(),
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

    fn frame_with_hole() -> Polygon<f64> {
        Polygon::new(
            LineString::new(vec![
                Coord { x: 0.0, y: 0.0 },
                Coord { x: 30.0, y: 0.0 },
                Coord { x: 30.0, y: 30.0 },
                Coord { x: 0.0, y: 30.0 },
                Coord { x: 0.0, y: 0.0 },
            ]),
            vec![LineString::new(vec![
                Coord { x: 10.0, y: 10.0 },
                Coord { x: 20.0, y: 10.0 },
                Coord { x: 20.0, y: 20.0 },
                Coord { x: 10.0, y: 20.0 },
                Coord { x: 10.0, y: 10.0 },
            ])],
        )
    }
}
