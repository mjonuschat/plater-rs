mod fixtures;

use plater_core::{
    BedConstraints, BedMargins, BedShape, BedSize, KeepOutZone, ModelTransform, PackRequest,
    PackWarning, PartSource, PlacementRotationStep, PrinterProfile, ResolvedPart, pack,
};
use tempfile::tempdir;

#[test]
fn pack_loads_extracts_expands_and_nests() {
    let temp = tempdir().unwrap();
    let path = fixtures::utf8_path(&temp.path().join("square.stl"));
    fixtures::write_ascii_square_stl(&path, 10.0);

    let result = pack(PackRequest {
        set_name: "brackets".to_owned(),
        printer: PrinterProfile {
            name: "mk4".to_owned(),
            bed: BedSize { x: 25.0, y: 15.0 },
            bed_shape: BedShape::Rectangle,
            constraints: Default::default(),
        },
        spacing: 0.0,
        rotation_step: PlacementRotationStep::Ninety,
        parts: vec![ResolvedPart {
            display_name: "square".to_owned(),
            source: PartSource::Path(path),
            quantity: 2,
            transform: ModelTransform::default(),
        }],
    })
    .unwrap();

    assert_eq!(result.parts.len(), 1);
    assert_eq!(result.plates.len(), 1);
    assert_eq!(result.plates[0].placements.len(), 2);
    assert!(result.warnings.is_empty());
}

#[test]
fn pack_returns_stable_results_across_runs() {
    let temp = tempdir().unwrap();
    let path = fixtures::utf8_path(&temp.path().join("square.stl"));
    fixtures::write_ascii_square_stl(&path, 10.0);

    let request = PackRequest {
        set_name: "brackets".to_owned(),
        printer: PrinterProfile {
            name: "mk4".to_owned(),
            bed: BedSize { x: 25.0, y: 15.0 },
            bed_shape: BedShape::Rectangle,
            constraints: Default::default(),
        },
        spacing: 0.0,
        rotation_step: PlacementRotationStep::Ninety,
        parts: vec![ResolvedPart {
            display_name: "square".to_owned(),
            source: PartSource::Path(path),
            quantity: 2,
            transform: ModelTransform::default(),
        }],
    };

    let first = pack(request.clone()).unwrap();
    let second = pack(request).unwrap();

    assert_eq!(first.plates, second.plates);
    assert_eq!(
        first.parts[0].footprint.canonical_fingerprint,
        second.parts[0].footprint.canonical_fingerprint
    );
}

#[test]
fn pack_bakes_model_transform_before_footprint_extraction() {
    use geo::BoundingRect;

    let temp = tempdir().unwrap();
    let path = fixtures::utf8_path(&temp.path().join("rect.stl"));
    fixtures::write_ascii_rect_stl(&path, 20.0, 10.0, 5.0);

    let result = pack(PackRequest {
        set_name: "brackets".to_owned(),
        printer: PrinterProfile {
            name: "mk4".to_owned(),
            bed: BedSize { x: 20.0, y: 20.0 },
            bed_shape: BedShape::Rectangle,
            constraints: Default::default(),
        },
        spacing: 0.0,
        rotation_step: PlacementRotationStep::None,
        parts: vec![ResolvedPart {
            display_name: "rect".to_owned(),
            source: PartSource::Path(path),
            quantity: 1,
            transform: ModelTransform {
                model_rotation_degrees: 90,
                scale_percent: 50,
            },
        }],
    })
    .unwrap();

    let mesh = &result.parts[0].mesh;
    let min_z = mesh
        .triangles
        .iter()
        .flat_map(|triangle| triangle.vertices)
        .map(|vertex| vertex.z)
        .fold(f32::INFINITY, f32::min);
    assert_eq!(min_z, 0.0);

    let bounds = result.parts[0].footprint.occupied.bounding_rect().unwrap();
    assert!((bounds.width() - 5.0).abs() < 0.000_1);
    assert!((bounds.height() - 10.0).abs() < 0.000_1);
    assert!((result.parts[0].footprint.area - 50.0).abs() < 0.000_1);
    assert_eq!(
        result.parts[0].transform,
        ModelTransform {
            model_rotation_degrees: 90,
            scale_percent: 50,
        }
    );
}

#[test]
fn non_cardinal_model_rotation_is_deterministic_across_pack_runs() {
    let temp = tempdir().unwrap();
    let path = fixtures::utf8_path(&temp.path().join("rect.stl"));
    fixtures::write_ascii_rect_stl(&path, 20.0, 10.0, 5.0);

    let request = PackRequest {
        set_name: "brackets".to_owned(),
        printer: PrinterProfile {
            name: "mk4".to_owned(),
            bed: BedSize { x: 40.0, y: 40.0 },
            bed_shape: BedShape::Rectangle,
            constraints: Default::default(),
        },
        spacing: 0.0,
        rotation_step: PlacementRotationStep::Ninety,
        parts: vec![ResolvedPart {
            display_name: "rect".to_owned(),
            source: PartSource::Path(path),
            quantity: 2,
            transform: ModelTransform {
                model_rotation_degrees: 45,
                scale_percent: 100,
            },
        }],
    };

    let first = pack(request.clone()).unwrap();
    let second = pack(request).unwrap();

    assert_eq!(first.plates, second.plates);
    assert_eq!(
        first.parts[0].footprint.canonical_fingerprint,
        second.parts[0].footprint.canonical_fingerprint
    );
    assert_eq!(first.parts[0].mesh, second.parts[0].mesh);
}

#[test]
fn central_keep_out_skips_centering_with_warning() {
    let temp = tempdir().unwrap();
    let path = fixtures::utf8_path(&temp.path().join("square.stl"));
    fixtures::write_ascii_square_stl(&path, 10.0);
    let request = PackRequest {
        set_name: "keepout".to_owned(),
        printer: PrinterProfile {
            name: "mk4".to_owned(),
            bed: BedSize { x: 60.0, y: 60.0 },
            bed_shape: BedShape::Rectangle,
            constraints: BedConstraints {
                margins: BedMargins::default(),
                keep_out_zones: vec![KeepOutZone {
                    left: 20.0,
                    bottom: 20.0,
                    right: 40.0,
                    top: 40.0,
                }],
            },
        },
        spacing: 0.0,
        rotation_step: PlacementRotationStep::None,
        parts: vec![ResolvedPart {
            display_name: "square".to_owned(),
            source: PartSource::Path(path),
            quantity: 1,
            transform: ModelTransform::default(),
        }],
    };

    let result = pack(request).unwrap();

    assert!(
        result
            .warnings
            .iter()
            .any(|warning| { matches!(warning, PackWarning::CenteringSkipped { plate: 1 }) })
    );
}
