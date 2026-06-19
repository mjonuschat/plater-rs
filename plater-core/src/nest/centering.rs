use geo::{BoundingRect, Coord, Rect};

use crate::footprint::quantize;
use crate::{PackError, PackablePart, Plate};

use super::geometry::{
    Bed, aabb_clear, clear_of, indexed_keep_out_shapes, inside_bed_with_clearance,
    required_bed_clearance, required_item_clearance, transform,
};

#[derive(Debug, Default)]
struct PlateValidation {
    bounds: bool,
    keep_out: bool,
    collision: bool,
}

impl PlateValidation {
    fn is_valid(&self) -> bool {
        !self.bounds && !self.keep_out && !self.collision
    }

    fn only_keep_out(&self) -> bool {
        self.keep_out && !self.bounds && !self.collision
    }
}

pub(super) fn center_plates(
    printer_name: &str,
    plates: &mut [Plate],
    parts: &[PackablePart],
    bed: &Bed,
    spacing: f64,
) -> Result<Vec<crate::PackWarning>, PackError> {
    let mut warnings = Vec::new();
    for plate in plates {
        if plate.placements.is_empty() {
            continue;
        }
        debug_assert!(
            validate_plate_layout(plate, parts, bed, spacing).is_ok(),
            "packed plate {} is invalid before centering",
            plate.index
        );

        let Some(bounds) = plate_centering_bounds(plate, parts, spacing) else {
            continue;
        };
        let dx = center_delta(
            bounds.min().x,
            bounds.max().x,
            bed.usable.left,
            bed.usable.right,
        );
        let dy = center_delta(
            bounds.min().y,
            bounds.max().y,
            bed.usable.bottom,
            bed.usable.top,
        );
        let mut centered = plate.clone();
        for placement in &mut centered.placements {
            placement.x += dx;
            placement.y += dy;
        }

        match validate_plate_position_constraints(&centered, parts, bed, spacing) {
            Ok(()) => *plate = centered,
            Err(validation) if !bed.keep_out_zones.is_empty() && validation.only_keep_out() => {
                warnings.push(crate::PackWarning::CenteringSkipped { plate: plate.index });
            }
            Err(validation) => {
                return Err(PackError::InvalidPrinterConstraints {
                    printer: printer_name.to_owned(),
                    message: format!(
                        "centering produced invalid plate {}: {validation:?}",
                        plate.index
                    ),
                });
            }
        }
    }
    Ok(warnings)
}

fn validate_plate_position_constraints(
    plate: &Plate,
    parts: &[PackablePart],
    bed: &Bed,
    spacing: f64,
) -> Result<(), PlateValidation> {
    let mut validation = PlateValidation::default();
    let keep_outs = indexed_keep_out_shapes(bed);

    for placement in &plate.placements {
        let part = &parts[placement.part_index];
        let shape = transform(&part.footprint.occupied, *placement);
        let bed_clearance =
            required_bed_clearance(spacing, part.footprint.simplification_tolerance);
        if !inside_bed_with_clearance(bed, &shape, bed_clearance) {
            validation.bounds = true;
        }

        let Some(candidate_bounds) = shape.bounding_rect() else {
            validation.bounds = true;
            continue;
        };
        for keep_out in &keep_outs {
            let clearance = required_item_clearance(
                spacing,
                part.footprint.simplification_tolerance,
                keep_out.simplification_tolerance,
            );
            if !aabb_clear(candidate_bounds, keep_out.bounds, clearance)
                && !clear_of(&shape, &keep_out.footprint, clearance)
            {
                validation.keep_out = true;
            }
        }
    }

    if validation.is_valid() {
        Ok(())
    } else {
        Err(validation)
    }
}

fn validate_plate_layout(
    plate: &Plate,
    parts: &[PackablePart],
    bed: &Bed,
    spacing: f64,
) -> Result<(), PlateValidation> {
    let mut validation = PlateValidation::default();
    let mut shapes = Vec::new();
    for placement in &plate.placements {
        let part = &parts[placement.part_index];
        let shape = transform(&part.footprint.occupied, *placement);
        let bed_clearance =
            required_bed_clearance(spacing, part.footprint.simplification_tolerance);
        if !inside_bed_with_clearance(bed, &shape, bed_clearance) {
            validation.bounds = true;
        }
        shapes.push((placement.part_index, shape));
    }

    let keep_outs = indexed_keep_out_shapes(bed);
    for (part_index, shape) in &shapes {
        let Some(candidate_bounds) = shape.bounding_rect() else {
            validation.bounds = true;
            continue;
        };
        for keep_out in &keep_outs {
            let clearance = required_item_clearance(
                spacing,
                parts[*part_index].footprint.simplification_tolerance,
                keep_out.simplification_tolerance,
            );
            if !aabb_clear(candidate_bounds, keep_out.bounds, clearance)
                && !clear_of(shape, &keep_out.footprint, clearance)
            {
                validation.keep_out = true;
            }
        }
    }

    for left_index in 0..shapes.len() {
        for right_index in (left_index + 1)..shapes.len() {
            let (left_part_index, left_shape) = &shapes[left_index];
            let (right_part_index, right_shape) = &shapes[right_index];
            let clearance = required_item_clearance(
                spacing,
                parts[*left_part_index].footprint.simplification_tolerance,
                parts[*right_part_index].footprint.simplification_tolerance,
            );
            if !clear_of(left_shape, right_shape, clearance) {
                validation.collision = true;
            }
        }
    }

    if validation.is_valid() {
        Ok(())
    } else {
        Err(validation)
    }
}

#[cfg(test)]
fn plate_bounds(plate: &Plate, parts: &[PackablePart]) -> Option<Rect<f64>> {
    let mut bounds = None;
    for placement in &plate.placements {
        let shape = transform(&parts[placement.part_index].footprint.occupied, *placement);
        let shape_bounds = shape.bounding_rect()?;
        bounds = Some(match bounds {
            None => shape_bounds,
            Some(current) => rect_union(current, shape_bounds),
        });
    }
    bounds
}

fn plate_centering_bounds(
    plate: &Plate,
    parts: &[PackablePart],
    spacing: f64,
) -> Option<Rect<f64>> {
    let mut bounds = None;
    for placement in &plate.placements {
        let part = &parts[placement.part_index];
        let shape = transform(&part.footprint.occupied, *placement);
        let shape_bounds = shape.bounding_rect()?;
        let clearance = required_bed_clearance(spacing, part.footprint.simplification_tolerance);
        let inflated = Rect::new(
            Coord {
                x: shape_bounds.min().x - clearance,
                y: shape_bounds.min().y - clearance,
            },
            Coord {
                x: shape_bounds.max().x + clearance,
                y: shape_bounds.max().y + clearance,
            },
        );
        bounds = Some(match bounds {
            None => inflated,
            Some(current) => rect_union(current, inflated),
        });
    }
    bounds
}

fn center_delta(min: f64, max: f64, target_min: f64, target_max: f64) -> f64 {
    let desired = quantize((target_min + target_max) / 2.0 - (min + max) / 2.0);
    let lower = target_min - min;
    let upper = target_max - max;

    if lower <= upper {
        desired.max(lower).min(upper)
    } else {
        desired
    }
}

fn rect_union(left: Rect<f64>, right: Rect<f64>) -> Rect<f64> {
    Rect::new(
        Coord {
            x: left.min().x.min(right.min().x),
            y: left.min().y.min(right.min().y),
        },
        Coord {
            x: left.max().x.max(right.max().x),
            y: left.max().y.max(right.max().y),
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use geo::{LineString, MultiPolygon, Polygon};

    use crate::{
        BedShape, Footprint, KeepOutZone, Mesh, ModelTransform, PackWarning, PartSource, Placement,
        UsableRect,
    };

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

    fn test_bed_with_usable(width: f64, height: f64, usable: UsableRect) -> Bed {
        Bed {
            width,
            height,
            usable,
            shape: BedShape::Rectangle,
            keep_out_zones: vec![],
        }
    }

    fn rect_part(name: &str, width: f64, height: f64) -> PackablePart {
        rect_part_with_tolerance(name, width, height, 0.0)
    }

    fn rect_part_with_tolerance(
        name: &str,
        width: f64,
        height: f64,
        simplification_tolerance: f64,
    ) -> PackablePart {
        let occupied = MultiPolygon(vec![rect_poly(0.0, 0.0, width, height)]);
        PackablePart {
            display_name: name.to_owned(),
            source: PartSource::Path(format!("{name}.stl").into()),
            transform: ModelTransform::default(),
            mesh: Mesh { triangles: vec![] },
            footprint: Footprint {
                occupied,
                area: width * height,
                island_count: 1,
                canonical_fingerprint: name.to_owned(),
                simplification_tolerance,
            },
        }
    }

    fn rect_poly(x: f64, y: f64, width: f64, height: f64) -> Polygon<f64> {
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

    #[test]
    fn rect_union_combines_rects() {
        let left = Rect::new(Coord { x: 10.0, y: 20.0 }, Coord { x: 30.0, y: 40.0 });
        let right = Rect::new(Coord { x: 5.0, y: 25.0 }, Coord { x: 35.0, y: 45.0 });

        let union = rect_union(left, right);

        assert_close(union.min().x, 5.0);
        assert_close(union.min().y, 20.0);
        assert_close(union.max().x, 35.0);
        assert_close(union.max().y, 45.0);
    }

    #[test]
    fn center_delta_does_not_panic_when_span_cannot_fit() {
        assert_close(center_delta(0.0, 20.0, 0.0, 10.0), -5.0);
    }

    #[test]
    fn plate_bounds_returns_union_for_multiple_placements() {
        let parts = vec![rect_part("left", 5.0, 6.0), rect_part("right", 7.0, 8.0)];
        let plate = Plate {
            index: 1,
            placements: vec![
                Placement {
                    part_index: 0,
                    x: 10.0,
                    y: 20.0,
                    rotation_degrees: 0,
                },
                Placement {
                    part_index: 1,
                    x: 30.0,
                    y: 15.0,
                    rotation_degrees: 0,
                },
            ],
            utilization: 0.0,
        };

        let bounds = plate_bounds(&plate, &parts).unwrap();

        assert_close(bounds.min().x, 10.0);
        assert_close(bounds.min().y, 15.0);
        assert_close(bounds.max().x, 37.0);
        assert_close(bounds.max().y, 26.0);
    }

    #[test]
    fn center_plates_moves_group_to_usable_rect_center_and_preserves_offsets() {
        let parts = vec![
            rect_part("first", 10.0, 10.0),
            rect_part("second", 10.0, 10.0),
        ];
        let mut plates = vec![Plate {
            index: 1,
            placements: vec![
                Placement {
                    part_index: 0,
                    x: 20.0,
                    y: 30.0,
                    rotation_degrees: 0,
                },
                Placement {
                    part_index: 1,
                    x: 35.0,
                    y: 40.0,
                    rotation_degrees: 0,
                },
            ],
            utilization: 0.0,
        }];
        let bed = test_bed_with_usable(
            120.0,
            140.0,
            UsableRect {
                left: 10.0,
                bottom: 20.0,
                right: 110.0,
                top: 120.0,
            },
        );

        let warnings = center_plates("test", &mut plates, &parts, &bed, 0.0).unwrap();

        assert!(warnings.is_empty());
        assert_close(plates[0].placements[0].x, 47.5);
        assert_close(plates[0].placements[0].y, 60.0);
        assert_close(plates[0].placements[1].x, 62.5);
        assert_close(plates[0].placements[1].y, 70.0);
        assert_close(plates[0].placements[1].x - plates[0].placements[0].x, 15.0);
        assert_close(plates[0].placements[1].y - plates[0].placements[0].y, 10.0);
    }

    #[test]
    fn center_plates_skips_when_keep_out_blocks_centered_target() {
        let parts = vec![rect_part("part", 10.0, 10.0)];
        let mut plates = vec![Plate {
            index: 1,
            placements: vec![Placement {
                part_index: 0,
                x: 1.0,
                y: 1.0,
                rotation_degrees: 0,
            }],
            utilization: 0.0,
        }];
        let mut bed = test_bed(100.0, 100.0);
        bed.keep_out_zones = vec![KeepOutZone {
            left: 40.0,
            bottom: 40.0,
            right: 60.0,
            top: 60.0,
        }];

        let warnings = center_plates("test", &mut plates, &parts, &bed, 0.0).unwrap();

        assert_eq!(warnings, vec![PackWarning::CenteringSkipped { plate: 1 }]);
        assert_close(plates[0].placements[0].x, 1.0);
        assert_close(plates[0].placements[0].y, 1.0);
    }

    #[test]
    fn center_plates_centers_clearance_envelope_for_asymmetric_edge_requirements() {
        let parts = vec![
            rect_part("low-tolerance", 5.0, 5.0),
            rect_part_with_tolerance("high-tolerance", 5.0, 5.0, 0.1),
        ];
        let mut plates = vec![Plate {
            index: 1,
            placements: vec![
                Placement {
                    part_index: 0,
                    x: 0.00125,
                    y: 1.0,
                    rotation_degrees: 0,
                },
                Placement {
                    part_index: 1,
                    x: 14.89875,
                    y: 1.0,
                    rotation_degrees: 0,
                },
            ],
            utilization: 0.0,
        }];
        let bed = test_bed(20.0, 10.0);

        let warnings = center_plates("test", &mut plates, &parts, &bed, 0.0).unwrap();

        assert!(warnings.is_empty());
        assert_close(plates[0].placements[0].x, 0.00125);
        assert_close(plates[0].placements[0].y, 2.5);
        assert_close(plates[0].placements[1].x, 14.89875);
        assert_close(plates[0].placements[1].y, 2.5);
    }
}
