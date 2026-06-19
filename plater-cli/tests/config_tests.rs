use camino::Utf8PathBuf;
use plater_cli::config::{
    CliOverrides, DefaultsConfig, Layout, PlacementRotationStepConfig, Slicer, SourceConfig,
    load_project_config, merge_configs,
};
use plater_cli::global_config::{ConfigSearchDirs, GlobalConfigRequest, load_global_config};
use plater_core::{BedMargins, BedShape, KeepOutZone};

#[test]
fn config_parses_project_sets_and_printers() {
    let config = load_project_config(
        r#"
        [printers.mk4]
        bed = { x = 250, y = 210 }

        [[sets]]
        name = "brackets"
        printer = "mk4"
        source = { type = "directories", directories = ["./input/brackets"] }
        include = ["left"]
        exclude = ["draft"]
        "#,
    )
    .unwrap();

    assert_eq!(
        config.printers["mk4"].to_profile("mk4").unwrap().bed.x,
        250.0
    );
    assert_eq!(config.sets[0].name, "brackets");
    assert_eq!(config.sets[0].include, vec!["left"]);
}

#[test]
fn merge_order_is_defaults_global_project_cli() {
    let global = load_project_config(
        r#"
        [defaults]
        output_dir = "global-out"
        spacing = 3.0
        placement_rotation_step_degrees = 180

        [printers.mk4]
        bed = { x = 240, y = 200 }
        "#,
    )
    .unwrap();

    let project = load_project_config(
        r#"
        [defaults]
        spacing = 2.0

        [printers.mk4]
        bed = { x = 250, y = 210 }

        [[sets]]
        name = "brackets"
        printer = "mk4"
        source = { type = "directories", directories = ["./input"] }
        "#,
    )
    .unwrap();

    let merged = merge_configs(
        Some(global),
        project,
        CliOverrides {
            output_dir: Some(Utf8PathBuf::from("cli-out")),
            ..CliOverrides::default()
        },
    )
    .unwrap();

    assert_eq!(merged.defaults.output_dir, Utf8PathBuf::from("cli-out"));
    assert_eq!(merged.defaults.spacing, 2.0);
    assert_eq!(
        merged.defaults.placement_rotation_step_degrees,
        PlacementRotationStepConfig::OneEighty
    );
    assert_eq!(
        merged.printers["mk4"].to_profile("mk4").unwrap().bed.x,
        250.0
    );
    assert_eq!(
        merged.warnings,
        vec!["local printer overrides global profile: mk4"]
    );
}

#[test]
fn built_in_default_printer_is_available_when_no_printers_are_defined() {
    let project = load_project_config(
        r#"
        [[sets]]
        name = "minimal"
        source = { type = "directories", directories = ["./input"] }
        "#,
    )
    .unwrap();

    let merged = merge_configs(None, project, CliOverrides::default()).unwrap();

    let default_printer = merged.printers["default"].to_profile("default").unwrap();
    assert_eq!(default_printer.bed.x, 300.0);
    assert_eq!(default_printer.bed.y, 300.0);
    assert_eq!(
        merged.printers["default"].constraints().unwrap().margins,
        BedMargins::default()
    );
    assert!(
        merged.printers["default"]
            .constraints()
            .unwrap()
            .keep_out_zones
            .is_empty()
    );
    assert_eq!(merged.sets[0].printer, "default");
    assert!(
        merged
            .warnings
            .iter()
            .any(|warning| { warning.contains("set minimal uses built-in default printer") })
    );
}

#[test]
fn project_can_override_built_in_default_printer_without_shadow_warning() {
    let project = load_project_config(
        r#"
        [printers.default]
        bed = { x = 180, y = 180 }

        [[sets]]
        name = "minimal"
        source = { type = "directories", directories = ["./input"] }
        "#,
    )
    .unwrap();

    let merged = merge_configs(None, project, CliOverrides::default()).unwrap();

    assert_eq!(
        merged.printers["default"]
            .to_profile("default")
            .unwrap()
            .bed
            .x,
        180.0
    );
    assert_eq!(merged.sets[0].printer, "default");
    assert!(merged.warnings.is_empty());
}

#[test]
fn explicit_rectangle_and_circle_beds_parse() {
    let config = load_project_config(
        r#"
        [printers.mk4]
        bed = { shape = "rectangle", x = 250, y = 210 }

        [printers.delta]
        bed = { shape = "circle", diameter = 220 }

        [[sets]]
        name = "round"
        printer = "delta"
        source = { type = "directories", directories = ["parts"] }
        "#,
    )
    .unwrap();

    let merged = merge_configs(None, config, CliOverrides::default()).unwrap();
    let delta = merged.printers["delta"].to_profile("delta").unwrap();
    assert_eq!(delta.bed.x, 220.0);
    assert_eq!(delta.bed.y, 220.0);
    assert_eq!(delta.bed_shape, BedShape::Circle { diameter: 220.0 });

    let mk4 = merged.printers["mk4"].to_profile("mk4").unwrap();
    assert_eq!(mk4.bed_shape, BedShape::Rectangle);
}

#[test]
fn circle_bed_rejects_xy_and_asymmetric_margin_syntax() {
    let mixed = load_project_config(
        r#"
        [printers.delta]
        bed = { shape = "circle", diameter = 220, x = 220 }
        "#,
    )
    .unwrap_err();
    assert!(format!("{mixed:#}").contains("config TOML could not be parsed"));

    let config = load_project_config(
        r#"
        [printers.delta]
        bed = { shape = "circle", diameter = 220 }
        margin = [1, 1, 1, 1]
        "#,
    )
    .unwrap();
    let error = merge_configs(None, config, CliOverrides::default()).unwrap_err();
    assert!(format!("{error:#}").contains("circular beds support only scalar margin"));
}

#[test]
fn rectangle_bed_rejects_diameter() {
    let error = load_project_config(
        r#"
        [printers.bad]
        bed = { shape = "rectangle", x = 200, y = 200, diameter = 200 }
        "#,
    )
    .unwrap_err();
    assert!(format!("{error:#}").contains("config TOML could not be parsed"));
}

#[test]
fn project_default_printer_override_warns_only_when_global_default_exists() {
    let global = load_project_config(
        r#"
        [printers.default]
        bed = { x = 250, y = 210 }
        "#,
    )
    .unwrap();
    let project = load_project_config(
        r#"
        [printers.default]
        bed = { x = 180, y = 180 }
        "#,
    )
    .unwrap();

    let merged = merge_configs(Some(global), project, CliOverrides::default()).unwrap();

    assert_eq!(
        merged.warnings,
        vec!["local printer overrides global profile: default"]
    );
}

#[test]
fn printer_margin_accepts_single_value_and_four_sides() {
    let project = load_project_config(
        r#"
        [printers.lele]
        bed = { x = 300, y = 300 }
        margin = 10

        [printers.uku]
        bed = { x = 150, y = 150 }
        margin = [8, 10, 12, 14]
        "#,
    )
    .unwrap();

    let merged = merge_configs(None, project, CliOverrides::default()).unwrap();

    assert_eq!(
        merged.printers["lele"].constraints().unwrap().margins,
        BedMargins::all(10.0)
    );
    assert_eq!(
        merged.printers["uku"].constraints().unwrap().margins,
        BedMargins {
            top: 8.0,
            right: 10.0,
            bottom: 12.0,
            left: 14.0,
        }
    );
}

#[test]
fn printer_keep_out_zones_parse_in_config_order() {
    let project = load_project_config(
        r#"
        [printers.lele]
        bed = { x = 300, y = 300 }
        keep_out_zones = [
          { left = 10, bottom = 10, right = 30, top = 30 },
          { left = 40, bottom = 20, right = 50, top = 60 },
        ]
        "#,
    )
    .unwrap();

    let merged = merge_configs(None, project, CliOverrides::default()).unwrap();

    assert_eq!(
        merged.printers["lele"]
            .constraints()
            .unwrap()
            .keep_out_zones,
        vec![
            KeepOutZone {
                left: 10.0,
                bottom: 10.0,
                right: 30.0,
                top: 30.0,
            },
            KeepOutZone {
                left: 40.0,
                bottom: 20.0,
                right: 50.0,
                top: 60.0,
            },
        ]
    );
}

#[test]
fn invalid_printer_constraints_fail_before_set_resolution() {
    for (config, expected) in [
        (
            r#"
            [printers.bad]
            bed = { x = 100, y = 100 }
            margin = [1, 2, 3]
            "#,
            "margin must be a number or [top, right, bottom, left]",
        ),
        (
            r#"
            [printers.bad]
            bed = { x = 100, y = 100 }
            margin = -1
            "#,
            "margin top must be finite and non-negative",
        ),
        (
            r#"
            [printers.bad]
            bed = { x = 100, y = 100 }
            margin = [60, 0, 60, 0]
            "#,
            "margins leave no usable rectangle",
        ),
        (
            r#"
            [printers.bad]
            bed = { x = 100, y = 100 }
            keep_out_zones = [{ left = 10, bottom = 10, right = 5, top = 30 }]
            "#,
            "left < right",
        ),
        (
            r#"
            [printers.bad]
            bed = { x = 100, y = 100 }
            keep_out_zones = [{ left = 90, bottom = 10, right = 110, top = 30 }]
            "#,
            "outside the bed",
        ),
    ] {
        let project = load_project_config(config).unwrap();
        let error = merge_configs(None, project, CliOverrides::default()).unwrap_err();
        assert!(
            format!("{error:#}").contains("invalid printer profile bad"),
            "expected printer context, got {error:#}"
        );
        assert!(
            format!("{error:#}").contains(expected),
            "expected {expected:?}, got {error:#}"
        );
    }
}

#[test]
fn path_like_printer_and_set_names_are_rejected_during_merge() {
    for (config, expected) in [
        (
            r#"
            [printers.".."]
            bed = { x = 250, y = 210 }
            "#,
            "printer name",
        ),
        (
            r#"
            [printers."bad/name"]
            bed = { x = 250, y = 210 }
            "#,
            "printer name",
        ),
        (
            r#"
            [printers.mk4]
            bed = { x = 250, y = 210 }

            [[sets]]
            name = "../escape"
            printer = "mk4"
            source = { type = "directories", directories = ["./input"] }
            "#,
            "set name",
        ),
        (
            r#"
            [printers.mk4]
            bed = { x = 250, y = 210 }

            [[sets]]
            name = "bad/name"
            printer = "mk4"
            source = { type = "directories", directories = ["./input"] }
            "#,
            "set name",
        ),
    ] {
        let project = load_project_config(config).unwrap();
        let error = merge_configs(None, project, CliOverrides::default()).unwrap_err();

        assert!(
            error.to_string().contains(expected),
            "expected {expected}, got {error:#}"
        );
    }
}

#[test]
fn manifest_source_parses_and_include_exclude_warns() {
    let project = load_project_config(
        r#"
        [[sets]]
        name = "listed"
        source = { type = "manifest", path = "./parts.txt" }
        include = ["gear"]
        exclude = ["draft"]
        "#,
    )
    .unwrap();

    let merged = merge_configs(None, project, CliOverrides::default()).unwrap();

    assert!(merged.warnings.iter().any(|warning| {
        warning.contains("set listed uses manifest source")
            && warning.contains("include/exclude filters are ignored")
    }));
}

#[test]
fn manifest_source_parses_inline_files() {
    let project = load_project_config(
        r#"
        [[sets]]
        name = "inline"
        source = { type = "manifest", files = ["../STLs/gear.stl", "../STLs/lever.stl 2"] }
        "#,
    )
    .unwrap();

    let merged = merge_configs(None, project, CliOverrides::default()).unwrap();

    let SourceConfig::Manifest { path, files } = &merged.sets[0].source else {
        panic!("expected manifest source");
    };
    assert_eq!(path, &None);
    assert_eq!(
        files.as_ref().unwrap(),
        &vec![
            "../STLs/gear.stl".to_owned(),
            "../STLs/lever.stl 2".to_owned()
        ]
    );
}

#[test]
fn manifest_source_rejects_missing_path_and_files() {
    let project = load_project_config(
        r#"
        [[sets]]
        name = "empty"
        source = { type = "manifest" }
        "#,
    )
    .unwrap();

    let error = merge_configs(None, project, CliOverrides::default()).unwrap_err();

    assert!(
        format!("{error:#}").contains("requires exactly one of path or files"),
        "error={error:#}"
    );
}

#[test]
fn manifest_source_rejects_both_path_and_files() {
    let project = load_project_config(
        r#"
        [[sets]]
        name = "ambiguous"
        source = { type = "manifest", path = "./parts.txt", files = ["part.stl"] }
        "#,
    )
    .unwrap();

    let error = merge_configs(None, project, CliOverrides::default()).unwrap_err();

    assert!(
        format!("{error:#}").contains("requires exactly one of path or files"),
        "error={error:#}"
    );
}

#[test]
fn inline_manifest_include_exclude_warns() {
    let project = load_project_config(
        r#"
        [[sets]]
        name = "inline"
        source = { type = "manifest", files = ["part.stl"] }
        include = ["gear"]
        exclude = ["draft"]
        "#,
    )
    .unwrap();

    let merged = merge_configs(None, project, CliOverrides::default()).unwrap();

    assert!(merged.warnings.iter().any(|warning| {
        warning.contains("set inline uses manifest source")
            && warning.contains("include/exclude filters are ignored")
    }));
}

#[test]
fn output_targeting_uses_global_project_cli_merge_order() {
    let global = load_project_config(
        r#"
        [defaults]
        slicer = "orcaslicer"
        layout = "per-plate"
        "#,
    )
    .unwrap();

    let project = load_project_config(
        r#"
        [defaults]
        slicer = "prusaslicer"
        layout = "multi"
        "#,
    )
    .unwrap();

    let merged = merge_configs(
        Some(global),
        project,
        CliOverrides {
            layout: Some(Layout::PerPlate),
            ..CliOverrides::default()
        },
    )
    .unwrap();

    assert_eq!(merged.defaults.slicer, Slicer::PrusaSlicer);
    assert_eq!(merged.defaults.layout, Layout::PerPlate);
}

#[test]
fn model_transform_defaults_merge_through_global_project_and_set() {
    let global = load_project_config(
        r#"
        [defaults]
        model_rotation_degrees = 45
        scale_percent = 80
        "#,
    )
    .unwrap();

    let project = load_project_config(
        r#"
        [defaults]
        model_rotation_degrees = 90

        [printers.mk4]
        bed = { x = 250, y = 210 }

        [[sets]]
        name = "brackets"
        printer = "mk4"
        scale_percent = 125
        source = { type = "directories", directories = ["./input"] }
        "#,
    )
    .unwrap();

    let merged = merge_configs(Some(global), project, CliOverrides::default()).unwrap();
    let transform =
        plater_cli::config::set_model_transform(&merged.defaults, &merged.sets[0]).unwrap();

    assert_eq!(merged.defaults.model_rotation_degrees, 90);
    assert_eq!(merged.defaults.scale_percent, 80);
    assert_eq!(transform.model_rotation_degrees, 90);
    assert_eq!(transform.scale_percent, 125);
}

#[test]
fn model_rotation_degrees_normalizes_modulo_360() {
    let project = load_project_config(
        r#"
        [defaults]
        model_rotation_degrees = 450
        "#,
    )
    .unwrap();

    let merged = merge_configs(None, project, CliOverrides::default()).unwrap();

    assert_eq!(merged.defaults.model_rotation_degrees, 90);
}

#[test]
fn invalid_scale_percent_is_rejected() {
    for scale in ["0", "10001"] {
        let project = load_project_config(&format!(
            r#"
            [defaults]
            scale_percent = {scale}
            "#
        ))
        .unwrap();

        let error = merge_configs(None, project, CliOverrides::default()).unwrap_err();

        assert!(error.to_string().contains("scale_percent"));
    }
}

#[test]
fn invalid_set_transform_is_rejected_during_merge() {
    let project = load_project_config(
        r#"
        [printers.mk4]
        bed = { x = 250, y = 210 }

        [[sets]]
        name = "bad"
        printer = "mk4"
        scale_percent = 10001
        source = { type = "directories", directories = ["./input"] }

        [[sets]]
        name = "good"
        printer = "mk4"
        source = { type = "directories", directories = ["./input"] }
        "#,
    )
    .unwrap();

    let error = merge_configs(None, project, CliOverrides::default()).unwrap_err();

    assert!(format!("{error:#}").contains("bad"));
    assert!(format!("{error:#}").contains("scale_percent"));
}

#[test]
fn set_transform_fields_are_allowed_but_output_targeting_stays_defaults_only() {
    let project = load_project_config(
        r#"
        [printers.mk4]
        bed = { x = 250, y = 210 }

        [[sets]]
        name = "brackets"
        printer = "mk4"
        model_rotation_degrees = 30
        scale_percent = 75
        source = { type = "directories", directories = ["./input"] }
        "#,
    )
    .unwrap();

    let merged = merge_configs(None, project, CliOverrides::default()).unwrap();
    let transform =
        plater_cli::config::set_model_transform(&merged.defaults, &merged.sets[0]).unwrap();

    assert_eq!(transform.model_rotation_degrees, 30);
    assert_eq!(transform.scale_percent, 75);
}

#[test]
fn global_output_targeting_is_honored_when_project_and_cli_are_unset() {
    let global = load_project_config(
        r#"
        [defaults]
        slicer = "orcaslicer"
        layout = "per-plate"
        "#,
    )
    .unwrap();
    let project = load_project_config("").unwrap();

    let merged = merge_configs(Some(global), project, CliOverrides::default()).unwrap();

    assert_eq!(merged.defaults.slicer, Slicer::OrcaSlicer);
    assert_eq!(merged.defaults.layout, Layout::PerPlate);
}

#[test]
fn slicer_and_layout_are_defaults_only() {
    let error = load_project_config(
        r#"
        [[sets]]
        name = "brackets"
        printer = "mk4"
        slicer = "prusaslicer"
        layout = "multi"
        source = { type = "directories", directories = ["./input"] }
        "#,
    )
    .unwrap_err();

    assert!(format!("{error:#}").contains("slicer"));
}

#[test]
fn invalid_rotation_is_rejected_by_allowlist() {
    let error = load_project_config(
        r#"
        [defaults]
        placement_rotation_step_degrees = 45
        "#,
    )
    .unwrap_err();

    assert!(format!("{error:#}").contains("45"));
}

#[test]
fn unknown_config_fields_are_rejected() {
    let error = load_project_config(
        r#"
        [defaults]
        spcing = 2.0
        "#,
    )
    .unwrap_err();

    assert!(format!("{error:#}").contains("spcing"));
}

#[test]
fn resolved_spacing_must_be_finite_and_non_negative() {
    for spacing in ["-1.0", "nan", "inf"] {
        let project = load_project_config(&format!(
            r#"
            [defaults]
            spacing = {spacing}
            "#
        ))
        .unwrap();

        let error = merge_configs(None, project, CliOverrides::default()).unwrap_err();

        assert!(error.to_string().contains("spacing"));
    }
}

#[test]
fn printer_bed_dimensions_must_be_finite_and_positive() {
    for dimension in ["0.0", "-1.0", "nan", "inf"] {
        let project = load_project_config(&format!(
            r#"
            [printers.mk4]
            bed = {{ x = {dimension}, y = 210 }}
            "#
        ))
        .unwrap();

        let error = merge_configs(None, project, CliOverrides::default()).unwrap_err();
        let error = format!("{error:#}");

        assert!(error.contains("invalid printer profile mk4"));
        assert!(error.contains("bed"));
    }
}

#[test]
fn sets_reference_existing_printer_profiles() {
    let project = load_project_config(
        r#"
        [[sets]]
        name = "brackets"
        printer = "missing"
        source = { type = "directories", directories = ["./input"] }
        "#,
    )
    .unwrap();

    let error = merge_configs(None, project, CliOverrides::default()).unwrap_err();

    assert!(
        error
            .to_string()
            .contains("set references missing printer profile: brackets -> missing")
    );
}

#[test]
fn global_config_must_not_define_sets() {
    let global = load_project_config(
        r#"
        [printers.mk4]
        bed = { x = 250, y = 210 }

        [[sets]]
        name = "global-set"
        printer = "mk4"
        source = { type = "directories", directories = ["./input"] }
        "#,
    )
    .unwrap();

    let project = load_project_config("").unwrap();
    let error = merge_configs(Some(global), project, CliOverrides::default()).unwrap_err();

    assert!(
        error
            .to_string()
            .contains("global config must not define sets")
    );
}

#[test]
fn auto_global_config_loads_first_existing_candidate() {
    let temp = tempfile::tempdir().unwrap();
    let platform = Utf8PathBuf::from_path_buf(temp.path().join("platform")).unwrap();
    let fallback = Utf8PathBuf::from_path_buf(temp.path().join("fallback")).unwrap();
    std::fs::create_dir_all(platform.parent().unwrap()).unwrap();
    std::fs::create_dir_all(fallback.parent().unwrap()).unwrap();
    std::fs::write(
        &fallback,
        r#"
        [defaults]
        spacing = 7.0
        "#,
    )
    .unwrap();

    let loaded = load_global_config(
        GlobalConfigRequest::Auto,
        &ConfigSearchDirs {
            candidates: vec![platform, fallback],
        },
    )
    .unwrap()
    .unwrap();

    let merged = merge_configs(
        Some(loaded),
        load_project_config("").unwrap(),
        CliOverrides::default(),
    )
    .unwrap();
    assert_eq!(merged.defaults.spacing, 7.0);
}

#[test]
fn explicit_global_config_path_disables_auto_candidates() {
    let temp = tempfile::tempdir().unwrap();
    let explicit = Utf8PathBuf::from_path_buf(temp.path().join("explicit.toml")).unwrap();
    let auto = Utf8PathBuf::from_path_buf(temp.path().join("auto.toml")).unwrap();
    std::fs::write(
        &explicit,
        r#"
        [defaults]
        spacing = 3.0
        "#,
    )
    .unwrap();
    std::fs::write(
        &auto,
        r#"
        [defaults]
        spacing = 9.0
        "#,
    )
    .unwrap();

    let loaded = load_global_config(
        GlobalConfigRequest::Explicit(explicit),
        &ConfigSearchDirs {
            candidates: vec![auto],
        },
    )
    .unwrap()
    .unwrap();

    let merged = merge_configs(
        Some(loaded),
        load_project_config("").unwrap(),
        CliOverrides::default(),
    )
    .unwrap();
    assert_eq!(merged.defaults.spacing, 3.0);
}

#[test]
fn no_global_config_disables_auto_candidates() {
    let temp = tempfile::tempdir().unwrap();
    let auto = Utf8PathBuf::from_path_buf(temp.path().join("auto.toml")).unwrap();
    std::fs::write(
        &auto,
        r#"
        [defaults]
        spacing = 9.0
        "#,
    )
    .unwrap();

    let loaded = load_global_config(
        GlobalConfigRequest::Disabled,
        &ConfigSearchDirs {
            candidates: vec![auto],
        },
    )
    .unwrap();

    assert!(loaded.is_none());
}

#[test]
fn invalid_auto_global_config_errors() {
    let temp = tempfile::tempdir().unwrap();
    let auto = Utf8PathBuf::from_path_buf(temp.path().join("auto.toml")).unwrap();
    std::fs::write(&auto, "[defaults]\nspacing = \"bad\"\n").unwrap();

    let error = load_global_config(
        GlobalConfigRequest::Auto,
        &ConfigSearchDirs {
            candidates: vec![auto],
        },
    )
    .unwrap_err();

    assert!(format!("{error:#}").contains("global config TOML could not be parsed"));
}

#[test]
fn auto_global_config_can_supply_default_printer() {
    let temp = tempfile::tempdir().unwrap();
    let auto = Utf8PathBuf::from_path_buf(temp.path().join("config.toml")).unwrap();
    std::fs::write(
        &auto,
        r#"
        [printers.default]
        bed = { x = 180, y = 180 }
        "#,
    )
    .unwrap();

    let global = load_global_config(
        GlobalConfigRequest::Auto,
        &ConfigSearchDirs {
            candidates: vec![auto],
        },
    )
    .unwrap();
    let project = load_project_config(
        r#"
        [[sets]]
        name = "minimal"
        source = { type = "directories", directories = ["./input"] }
        "#,
    )
    .unwrap();

    let merged = merge_configs(global, project, CliOverrides::default()).unwrap();

    assert_eq!(
        merged.printers["default"]
            .to_profile("default")
            .unwrap()
            .bed
            .x,
        180.0
    );
    assert!(merged.warnings.is_empty());
}

#[test]
fn built_in_defaults_match_v0_1_spec() {
    let defaults = DefaultsConfig::default();

    assert_eq!(defaults.output_dir, Utf8PathBuf::from("output"));
    assert_eq!(defaults.spacing, 2.0);
    assert_eq!(defaults.slicer, Slicer::PrusaSlicer);
    assert_eq!(defaults.layout, Layout::Multi);
    assert_eq!(
        defaults.placement_rotation_step_degrees,
        PlacementRotationStepConfig::Ninety
    );
}
