use geo::MultiPolygon;
use plater_core::{
    BedSize, Footprint, ModelTransform, PackRequest, PartSource, PlacementRotationStep,
    PrinterProfile, ResolvedPart,
};

#[test]
fn rotation_step_uses_v0_1_allowlist() {
    assert_eq!(
        PlacementRotationStep::try_from(90).unwrap().angles(),
        [0, 90, 180, 270]
    );
    assert_eq!(
        PlacementRotationStep::try_from(180).unwrap().angles(),
        [0, 180]
    );
    assert_eq!(PlacementRotationStep::try_from(360).unwrap().angles(), [0]);
    assert!(PlacementRotationStep::try_from(45).is_err());
}

#[test]
fn printer_inner_bed_applies_spacing_on_all_edges() {
    let printer = PrinterProfile {
        name: "mk4".to_owned(),
        bed: BedSize { x: 250.0, y: 210.0 },
    };

    assert_eq!(printer.inner_bed(2.0), Some(BedSize { x: 246.0, y: 206.0 }));
    assert_eq!(printer.inner_bed(130.0), None);
}

#[test]
fn printer_inner_bed_rejects_invalid_spacing() {
    let printer = PrinterProfile {
        name: "mk4".to_owned(),
        bed: BedSize { x: 250.0, y: 210.0 },
    };

    assert_eq!(printer.inner_bed(-1.0), None);
    assert_eq!(printer.inner_bed(f64::NAN), None);
    assert_eq!(printer.inner_bed(f64::INFINITY), None);
}

#[test]
fn resolved_part_has_stable_display_identity() {
    let part = ResolvedPart {
        display_name: "gear_2".to_owned(),
        source: PartSource::Path("input/subdir/gear_x3.stl".into()),
        quantity: 3,
        transform: ModelTransform::default(),
    };

    assert_eq!(part.display_name, "gear_2");
    assert_eq!(part.quantity, 3);
}

#[test]
fn pack_request_keeps_resolved_model_separate_from_cli_config() {
    let request = PackRequest {
        set_name: "brackets".to_owned(),
        printer: PrinterProfile {
            name: "mk4".to_owned(),
            bed: BedSize { x: 250.0, y: 210.0 },
        },
        spacing: 2.0,
        rotation_step: PlacementRotationStep::Ninety,
        parts: vec![ResolvedPart {
            display_name: "gear".to_owned(),
            source: PartSource::Path("input/gear_x2.stl".into()),
            quantity: 2,
            transform: ModelTransform::default(),
        }],
    };

    assert_eq!(request.set_name, "brackets");
    assert_eq!(request.parts[0].quantity, 2);
}

#[test]
fn footprint_preserves_topology_metadata() {
    let footprint = Footprint {
        occupied: MultiPolygon(vec![]),
        area: 0.0,
        island_count: 0,
        canonical_fingerprint: String::new(),
        simplification_tolerance: 0.0,
    };

    assert_eq!(footprint.island_count, 0);
}
