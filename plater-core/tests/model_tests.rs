use geo::MultiPolygon;
use plater_core::{
    BedConstraints, BedMargins, BedShape, BedSize, Footprint, KeepOutZone, ModelTransform,
    PackRequest, PartSource, PlacementRotationStep, PrinterProfile, ResolvedPart, UsableRect,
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
fn printer_usable_rect_applies_margins() {
    let printer = PrinterProfile {
        name: "mk4".to_owned(),
        bed: BedSize { x: 250.0, y: 210.0 },
        bed_shape: BedShape::Rectangle,
        constraints: BedConstraints {
            margins: BedMargins {
                top: 8.0,
                right: 10.0,
                bottom: 12.0,
                left: 14.0,
            },
            keep_out_zones: vec![],
        },
    };

    assert_eq!(
        printer.usable_rect().unwrap(),
        UsableRect {
            left: 14.0,
            bottom: 12.0,
            right: 240.0,
            top: 202.0,
        }
    );
}

#[test]
fn default_constraints_leave_full_bed_usable() {
    let printer = PrinterProfile {
        name: "default".to_owned(),
        bed: BedSize { x: 300.0, y: 300.0 },
        bed_shape: BedShape::Rectangle,
        constraints: BedConstraints::default(),
    };

    assert_eq!(
        printer.usable_rect().unwrap(),
        UsableRect {
            left: 0.0,
            bottom: 0.0,
            right: 300.0,
            top: 300.0,
        }
    );
}

#[test]
fn circular_bed_uses_square_bounding_rect() {
    let printer = PrinterProfile {
        name: "delta".to_owned(),
        bed: BedSize { x: 220.0, y: 220.0 },
        bed_shape: BedShape::Circle { diameter: 220.0 },
        constraints: BedConstraints::default(),
    };

    assert_eq!(
        printer.usable_rect().unwrap(),
        UsableRect {
            left: 0.0,
            bottom: 0.0,
            right: 220.0,
            top: 220.0,
        }
    );
    assert_eq!(printer.bed_shape, BedShape::Circle { diameter: 220.0 });
}

#[test]
fn circular_bed_rejects_non_square_resolved_bounds() {
    let printer = PrinterProfile {
        name: "bad-delta".to_owned(),
        bed: BedSize { x: 220.0, y: 210.0 },
        bed_shape: BedShape::Circle { diameter: 220.0 },
        constraints: BedConstraints::default(),
    };

    let error = printer.validate_constraints().unwrap_err();
    assert!(error.contains("circular bed diameter must match square bed bounds"));
}

#[test]
fn circular_bed_rejects_asymmetric_resolved_margins() {
    let printer = PrinterProfile {
        name: "bad-delta".to_owned(),
        bed: BedSize { x: 220.0, y: 220.0 },
        bed_shape: BedShape::Circle { diameter: 220.0 },
        constraints: BedConstraints {
            margins: BedMargins {
                top: 5.0,
                right: 0.0,
                bottom: 5.0,
                left: 0.0,
            },
            keep_out_zones: vec![],
        },
    };

    let error = printer.validate_constraints().unwrap_err();
    assert!(error.contains("circular beds require equal margins"));
}

#[test]
fn invalid_constraints_report_specific_message() {
    let printer = PrinterProfile {
        name: "bad".to_owned(),
        bed: BedSize { x: 100.0, y: 100.0 },
        bed_shape: BedShape::Rectangle,
        constraints: BedConstraints {
            margins: BedMargins {
                top: 60.0,
                right: 0.0,
                bottom: 60.0,
                left: 0.0,
            },
            keep_out_zones: vec![],
        },
    };

    let error = printer
        .validate_constraints()
        .expect_err("margins should leave no usable area");
    assert!(error.contains("margins leave no usable rectangle"));
}

#[test]
fn usable_rect_rejects_negative_margins_directly() {
    let printer = PrinterProfile {
        name: "bad".to_owned(),
        bed: BedSize { x: 100.0, y: 100.0 },
        bed_shape: BedShape::Rectangle,
        constraints: BedConstraints {
            margins: BedMargins {
                top: -1.0,
                right: 0.0,
                bottom: 0.0,
                left: 0.0,
            },
            keep_out_zones: vec![],
        },
    };

    let error = printer.usable_rect().unwrap_err();
    assert!(error.contains("margin top must be finite and non-negative"));
}

#[test]
fn keep_out_zone_must_be_inside_full_bed() {
    let printer = PrinterProfile {
        name: "bad-zone".to_owned(),
        bed: BedSize { x: 100.0, y: 100.0 },
        bed_shape: BedShape::Rectangle,
        constraints: BedConstraints {
            margins: BedMargins::default(),
            keep_out_zones: vec![KeepOutZone {
                left: 90.0,
                bottom: 10.0,
                right: 110.0,
                top: 20.0,
            }],
        },
    };

    let error = printer.validate_constraints().unwrap_err();
    assert!(error.contains("keep-out zone is outside the bed"));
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
            bed_shape: BedShape::Rectangle,
            constraints: BedConstraints::default(),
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
