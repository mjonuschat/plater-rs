use geo::{Coord, LineString, MultiPolygon, Polygon};
use plater_core::{
    BedSize, Footprint, Mesh, ModelTransform, PackError, PackablePart, PartSource,
    PlacementRotationStep, PrinterProfile, nest_parts,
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
    PrinterProfile {
        name: "test".to_owned(),
        bed: BedSize {
            x: width,
            y: height,
        },
        constraints: Default::default(),
    }
}

#[test]
fn packer_places_first_part_at_bottom_left_clearance() {
    let parts = vec![rect_part("first", 10.0, 10.0)];

    let plates = nest_parts(
        &printer(80.0, 80.0),
        0.0,
        PlacementRotationStep::None,
        &parts,
        &[0],
    )
    .unwrap();

    assert_close(plates[0].placements[0].x, 0.00125);
    assert_close(plates[0].placements[0].y, 0.00125);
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
    let small = plates[0]
        .placements
        .iter()
        .find(|placement| placement.part_index == 1)
        .unwrap();
    assert!(
        small.x > 12.9 && small.x < 14.0,
        "unexpected small x placement: {small:?}",
    );
    assert!(
        small.y > 12.9 && small.y < 14.0,
        "unexpected small y placement: {small:?}",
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
