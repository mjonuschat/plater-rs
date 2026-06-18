mod fixtures;

use std::sync::Mutex;

use plater_core::{
    BedShape, BedSize, ModelTransform, PackProgress, PackRequest, PartSource,
    PlacementRotationStep, PrinterProfile, ResolvedPart, pack_with_progress,
};
use tempfile::tempdir;

#[test]
fn pack_with_progress_reports_preparation_and_packing() {
    let temp = tempdir().unwrap();
    let path = fixtures::utf8_path(&temp.path().join("square.stl"));
    fixtures::write_ascii_square_stl(&path, 10.0);

    let events = Mutex::new(Vec::new());
    let result = pack_with_progress(
        PackRequest {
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
        },
        &|event| events.lock().unwrap().push(event),
    )
    .unwrap();

    assert_eq!(result.plates.len(), 1);
    assert_eq!(
        events.into_inner().unwrap(),
        vec![
            PackProgress::PartPrepared {
                current: 1,
                total: 1,
                display_name: "square".to_owned(),
            },
            PackProgress::PackingStarted { instance_count: 2 },
            PackProgress::PlacementStarted {
                current: 1,
                total: 2,
                display_name: "square".to_owned(),
            },
            PackProgress::PlacementStarted {
                current: 2,
                total: 2,
                display_name: "square".to_owned(),
            },
        ]
    );
}
