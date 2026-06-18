use geo::{Coord, LineString, MultiPolygon, Polygon};
use plater_core::{
    BedConstraints, BedMargins, BedShape, BedSize, Footprint, KeepOutZone, Mesh, ModelTransform,
    PackError, PackablePart, PartSource, PlacementRotationStep, PrinterProfile, nest_parts,
};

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

fn rect_part(name: &str, width: f64, height: f64) -> PackablePart {
    part_with_tolerance(
        name,
        MultiPolygon(vec![rect_poly(0.0, 0.0, width, height)]),
        width * height,
        0.0,
    )
}

fn simplified_rect_part(name: &str, width: f64, height: f64, tolerance: f64) -> PackablePart {
    part_with_tolerance(
        name,
        MultiPolygon(vec![rect_poly(0.0, 0.0, width, height)]),
        width * height,
        tolerance,
    )
}

fn frame_part(name: &str) -> PackablePart {
    part(
        name,
        MultiPolygon(vec![Polygon::new(
            rect_poly(0.0, 0.0, 40.0, 40.0).exterior().clone(),
            vec![rect_poly(12.0, 12.0, 16.0, 16.0).exterior().clone()],
        )]),
        1344.0,
    )
}

fn pocket_part(name: &str) -> PackablePart {
    let polygon = Polygon::new(
        LineString::new(vec![
            Coord { x: 0.0, y: 0.0 },
            Coord { x: 36.0, y: 0.0 },
            Coord { x: 36.0, y: 10.0 },
            Coord { x: 14.0, y: 10.0 },
            Coord { x: 14.0, y: 26.0 },
            Coord { x: 36.0, y: 26.0 },
            Coord { x: 36.0, y: 36.0 },
            Coord { x: 0.0, y: 36.0 },
            Coord { x: 0.0, y: 0.0 },
        ]),
        vec![],
    );
    part(name, MultiPolygon(vec![polygon]), 944.0)
}

fn multi_island_part(name: &str) -> PackablePart {
    part(
        name,
        MultiPolygon(vec![
            rect_poly(0.0, 0.0, 10.0, 10.0),
            rect_poly(30.0, 0.0, 10.0, 10.0),
        ]),
        200.0,
    )
}

fn part(name: &str, occupied: MultiPolygon<f64>, area: f64) -> PackablePart {
    part_with_tolerance(name, occupied, area, 0.0)
}

fn part_with_tolerance(
    name: &str,
    occupied: MultiPolygon<f64>,
    area: f64,
    simplification_tolerance: f64,
) -> PackablePart {
    let island_count = occupied.0.len();
    PackablePart {
        display_name: name.to_owned(),
        source: PartSource::Path(format!("{name}.stl").into()),
        transform: ModelTransform::default(),
        mesh: Mesh { triangles: vec![] },
        footprint: Footprint {
            occupied,
            area,
            island_count,
            canonical_fingerprint: name.to_owned(),
            simplification_tolerance,
        },
    }
}

fn printer(width: f64, height: f64) -> PrinterProfile {
    constrained_printer(width, height, BedConstraints::default())
}

fn constrained_printer(width: f64, height: f64, constraints: BedConstraints) -> PrinterProfile {
    PrinterProfile {
        name: "test".to_owned(),
        bed: BedSize {
            x: width,
            y: height,
        },
        bed_shape: BedShape::Rectangle,
        constraints,
    }
}

fn circular_printer(diameter: f64) -> PrinterProfile {
    PrinterProfile {
        name: "delta".to_owned(),
        bed: BedSize {
            x: diameter,
            y: diameter,
        },
        bed_shape: BedShape::Circle { diameter },
        constraints: BedConstraints::default(),
    }
}

#[test]
fn packer_centers_single_part_on_unconstrained_bed() {
    let parts = vec![rect_part("first", 10.0, 10.0)];

    let plates = nest_parts(
        &printer(80.0, 80.0),
        0.0,
        PlacementRotationStep::None,
        &parts,
        &[0],
    )
    .unwrap();

    assert_close(plates[0].placements[0].x, 35.0);
    assert_close(plates[0].placements[0].y, 35.0);
}

#[test]
fn circular_bed_centers_first_part_after_packing() {
    let parts = vec![rect_part("part", 20.0, 20.0)];

    let plates = nest_parts(
        &circular_printer(100.0),
        0.0,
        PlacementRotationStep::None,
        &parts,
        &[0],
    )
    .unwrap();

    assert_eq!(plates.len(), 1);
    let placement = plates[0].placements[0];
    assert_close(placement.x, 40.0);
    assert_close(placement.y, 40.0);
}

#[test]
fn circular_bed_rejects_part_that_only_fits_bounding_square_corner() {
    let parts = vec![rect_part("corner-only", 36.0, 36.0)];

    let error = nest_parts(
        &circular_printer(50.0),
        0.0,
        PlacementRotationStep::None,
        &parts,
        &[0],
    )
    .unwrap_err();

    assert!(matches!(error, PackError::PartDoesNotFit { .. }));
}

#[test]
fn circular_bed_scalar_margin_shrinks_usable_radius() {
    let parts = vec![rect_part("too-wide-after-margin", 60.0, 60.0)];
    let printer = PrinterProfile {
        name: "delta".to_owned(),
        bed: BedSize { x: 100.0, y: 100.0 },
        bed_shape: BedShape::Circle { diameter: 100.0 },
        constraints: BedConstraints {
            margins: BedMargins::all(10.0),
            keep_out_zones: vec![],
        },
    };

    let error = nest_parts(&printer, 0.0, PlacementRotationStep::None, &parts, &[0]).unwrap_err();

    assert!(matches!(error, PackError::PartDoesNotFit { .. }));
}

#[test]
fn circular_bed_keep_out_zone_blocks_center_target() {
    let parts = vec![rect_part("part", 10.0, 10.0)];
    let printer = PrinterProfile {
        name: "delta".to_owned(),
        bed: BedSize { x: 100.0, y: 100.0 },
        bed_shape: BedShape::Circle { diameter: 100.0 },
        constraints: BedConstraints {
            margins: BedMargins::default(),
            keep_out_zones: vec![KeepOutZone {
                left: 40.0,
                bottom: 40.0,
                right: 60.0,
                top: 60.0,
            }],
        },
    };

    let plates = nest_parts(&printer, 0.0, PlacementRotationStep::None, &parts, &[0]).unwrap();

    assert_eq!(plates.len(), 1);
    let placement = plates[0].placements[0];
    assert!(
        placement.x + 10.0 <= 40.0
            || placement.x >= 60.0
            || placement.y + 10.0 <= 40.0
            || placement.y >= 60.0
    );
}

#[test]
fn margin_constrains_and_centers_inside_usable_rect() {
    let parts = vec![rect_part("part", 10.0, 10.0)];
    let printer = constrained_printer(
        100.0,
        80.0,
        BedConstraints {
            margins: BedMargins {
                top: 10.0,
                right: 20.0,
                bottom: 5.0,
                left: 15.0,
            },
            keep_out_zones: vec![],
        },
    );

    let plates = nest_parts(&printer, 0.0, PlacementRotationStep::None, &parts, &[0]).unwrap();

    let placement = plates[0].placements[0];
    assert_close(placement.x, 42.5);
    assert_close(placement.y, 32.5);
}

#[test]
fn centering_preserves_relative_offsets() {
    let parts = vec![rect_part("a", 10.0, 10.0), rect_part("b", 10.0, 10.0)];

    let plates = nest_parts(
        &printer(80.0, 80.0),
        0.0,
        PlacementRotationStep::None,
        &parts,
        &[0, 1],
    )
    .unwrap();

    assert_eq!(plates.len(), 1);
    let first = plates[0].placements[0];
    let second = plates[0].placements[1];
    assert!(
        (10.001..10.002).contains(&(second.x - first.x).abs()),
        "expected spacing epsilon to be preserved, got {:?}",
        (second.x - first.x).abs()
    );
    assert_close(second.y, first.y);
}

#[test]
fn packer_places_small_part_inside_existing_through_hole() {
    let parts = vec![frame_part("frame"), rect_part("small", 8.0, 8.0)];

    let plates = nest_parts(
        &printer(45.0, 80.0),
        0.5,
        PlacementRotationStep::None,
        &parts,
        &[0, 1],
    )
    .unwrap();

    assert_eq!(plates.len(), 1);
    assert_eq!(plates[0].placements.len(), 2);
    let frame = plates[0]
        .placements
        .iter()
        .find(|placement| placement.part_index == 0)
        .unwrap();
    let small = plates[0]
        .placements
        .iter()
        .find(|placement| placement.part_index == 1)
        .unwrap();
    let relative_x = small.x - frame.x;
    let relative_y = small.y - frame.y;
    assert!(
        relative_x > 12.49 && relative_x < 12.51,
        "unexpected small x placement relative to frame: frame={frame:?} small={small:?}",
    );
    assert!(
        relative_y > 12.49 && relative_y < 12.51,
        "unexpected small y placement relative to frame: frame={frame:?} small={small:?}",
    );
}

#[test]
fn packer_places_small_part_inside_open_concave_pocket() {
    let parts = vec![pocket_part("pocket"), rect_part("small", 8.0, 8.0)];

    let plates = nest_parts(
        &printer(80.0, 80.0),
        0.5,
        PlacementRotationStep::None,
        &parts,
        &[0, 1],
    )
    .unwrap();

    assert_eq!(plates.len(), 1);
    assert_eq!(plates[0].placements.len(), 2);
}

#[test]
fn packer_preserves_multi_island_empty_space() {
    let parts = vec![multi_island_part("islands"), rect_part("small", 8.0, 8.0)];

    let plates = nest_parts(
        &printer(100.0, 60.0),
        0.5,
        PlacementRotationStep::None,
        &parts,
        &[0, 1],
    )
    .unwrap();

    assert_eq!(plates.len(), 1);
    assert_eq!(plates[0].placements.len(), 2);
}

#[test]
fn packer_rejects_exact_contact_by_opening_second_plate() {
    let parts = vec![rect_part("a", 10.0, 10.0), rect_part("b", 10.0, 10.0)];

    let plates = nest_parts(
        &printer(20.0, 10.2),
        0.0,
        PlacementRotationStep::None,
        &parts,
        &[0, 1],
    )
    .unwrap();

    assert_eq!(plates.len(), 2);
}

#[test]
fn packer_inflates_clearance_for_simplified_footprints() {
    let parts = vec![
        simplified_rect_part("a", 10.0, 10.0, 0.1),
        simplified_rect_part("b", 10.0, 10.0, 0.1),
    ];

    let plates = nest_parts(
        &printer(20.3, 11.0),
        0.0,
        PlacementRotationStep::None,
        &parts,
        &[0, 1],
    )
    .unwrap();

    assert_eq!(plates.len(), 2);
}

#[test]
fn packer_rotates_part_when_only_rotated_footprint_fits() {
    let parts = vec![rect_part("bar", 30.0, 10.0)];

    let plates = nest_parts(
        &printer(15.0, 40.0),
        0.0,
        PlacementRotationStep::Ninety,
        &parts,
        &[0],
    )
    .unwrap();

    assert_eq!(plates[0].placements[0].rotation_degrees, 90);
    assert!(plates[0].placements[0].x > 0.0);
}

#[test]
fn packer_rejects_part_that_cannot_fit_empty_bed() {
    let parts = vec![rect_part("too_big", 30.0, 30.0)];

    let error = nest_parts(
        &printer(25.0, 25.0),
        0.5,
        PlacementRotationStep::None,
        &parts,
        &[0],
    )
    .unwrap_err();

    assert!(matches!(error, PackError::PartDoesNotFit { .. }));
}

#[test]
fn invalid_printer_constraints_are_reported_before_packing() {
    let parts = vec![rect_part("part", 10.0, 10.0)];
    let printer = constrained_printer(
        20.0,
        20.0,
        BedConstraints {
            margins: BedMargins {
                top: 10.0,
                right: 0.0,
                bottom: 10.0,
                left: 0.0,
            },
            keep_out_zones: vec![],
        },
    );

    let error = nest_parts(&printer, 0.0, PlacementRotationStep::None, &parts, &[0]).unwrap_err();

    assert!(matches!(
        error,
        PackError::InvalidPrinterConstraints { printer, message }
            if printer == "test" && message.contains("margins leave no usable rectangle")
    ));
}

#[test]
fn keep_out_zone_rejects_part_when_no_space_remains() {
    let parts = vec![rect_part("part", 10.0, 10.0)];
    let printer = constrained_printer(
        30.0,
        30.0,
        BedConstraints {
            margins: BedMargins::default(),
            keep_out_zones: vec![KeepOutZone {
                left: 0.0,
                bottom: 0.0,
                right: 19.999,
                top: 30.0,
            }],
        },
    );

    let error = nest_parts(&printer, 0.0, PlacementRotationStep::None, &parts, &[0]).unwrap_err();

    assert!(matches!(error, PackError::PartDoesNotFit { .. }));
}

#[test]
fn keep_out_zone_allows_placement_in_remaining_area() {
    let parts = vec![rect_part("part", 10.0, 10.0)];
    let printer = constrained_printer(
        40.0,
        40.0,
        BedConstraints {
            margins: BedMargins::default(),
            keep_out_zones: vec![KeepOutZone {
                left: 0.0,
                bottom: 0.0,
                right: 20.0,
                top: 40.0,
            }],
        },
    );

    let plates = nest_parts(&printer, 0.0, PlacementRotationStep::None, &parts, &[0]).unwrap();

    assert_eq!(plates.len(), 1);
    assert!(plates[0].placements[0].x > 20.0);
}

#[test]
fn keep_out_edges_seed_candidate_positions() {
    let parts = vec![rect_part("part", 8.0, 8.0)];
    let printer = constrained_printer(
        40.0,
        40.0,
        BedConstraints {
            margins: BedMargins::all(2.0),
            keep_out_zones: vec![KeepOutZone {
                left: 2.0,
                bottom: 0.0,
                right: 28.0,
                top: 28.0,
            }],
        },
    );

    let plates = nest_parts(&printer, 0.0, PlacementRotationStep::None, &parts, &[0]).unwrap();

    assert_eq!(plates.len(), 1);
    let placement = plates[0].placements[0];
    assert!(
        placement.x > 28.0 || placement.y > 28.0,
        "expected placement around keep-out edge, got {placement:?}"
    );
}

#[test]
fn packer_returns_identical_placements_across_runs() {
    let parts = vec![frame_part("frame"), rect_part("small", 8.0, 8.0)];

    let first = nest_parts(
        &printer(80.0, 80.0),
        0.5,
        PlacementRotationStep::None,
        &parts,
        &[0, 1],
    )
    .unwrap();
    let second = nest_parts(
        &printer(80.0, 80.0),
        0.5,
        PlacementRotationStep::None,
        &parts,
        &[0, 1],
    )
    .unwrap();

    assert_eq!(first, second);
}

fn assert_close(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() < 0.000_001,
        "expected {actual} to be close to {expected}",
    );
}
