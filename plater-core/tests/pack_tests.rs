mod fixtures;

use plater_core::{
    BedSize, ModelTransform, PackRequest, PartSource, PlacementRotationStep, PrinterProfile,
    ResolvedPart, pack,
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
