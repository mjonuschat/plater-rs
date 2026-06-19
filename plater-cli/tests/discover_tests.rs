use std::fs;

use camino::Utf8Path;
use plater_cli::discover::{
    discover_inline_manifest, discover_manifest, discover_set, parse_part_filename,
};
use plater_core::ModelTransform;
use tempfile::Builder;

#[cfg(all(unix, not(target_os = "macos")))]
use std::ffi::OsString;
#[cfg(all(unix, not(target_os = "macos")))]
use std::os::unix::ffi::OsStringExt;

fn touch(path: &Utf8Path) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, b"solid empty\nendsolid empty\n").unwrap();
}

#[test]
fn terminal_directives_are_composable_and_case_sensitive() {
    let identity = ModelTransform::default();

    let parsed = parse_part_filename("gear_r90_s50_x12.stl", identity).unwrap();
    assert_eq!(parsed.display_base, "gear");
    assert_eq!(parsed.quantity, 12);
    assert_eq!(parsed.transform.model_rotation_degrees, 90);
    assert_eq!(parsed.transform.scale_percent, 50);

    let parsed = parse_part_filename("gear_x12_s125_r450.stl", identity).unwrap();
    assert_eq!(parsed.display_base, "gear");
    assert_eq!(parsed.quantity, 12);
    assert_eq!(parsed.transform.model_rotation_degrees, 90);
    assert_eq!(parsed.transform.scale_percent, 125);

    let parsed = parse_part_filename("gear_X12_R90_S50.stl", identity).unwrap();
    assert_eq!(parsed.display_base, "gear_X12_R90_S50");
    assert_eq!(parsed.quantity, 1);
    assert_eq!(parsed.transform, identity);
}

#[test]
fn middle_marker_text_is_literal_basename_text() {
    let parsed =
        parse_part_filename("BTT_xSB_PCB_Mount_r90.stl", ModelTransform::default()).unwrap();

    assert_eq!(parsed.display_base, "BTT_xSB_PCB_Mount");
    assert_eq!(parsed.quantity, 1);
    assert_eq!(parsed.transform.model_rotation_degrees, 90);

    let parsed = parse_part_filename("gear_x2_spare_x3.stl", ModelTransform::default()).unwrap();

    assert_eq!(parsed.display_base, "gear_x2_spare");
    assert_eq!(parsed.quantity, 3);

    let parsed = parse_part_filename("x4.stl", ModelTransform::default()).unwrap();

    assert_eq!(parsed.display_base, "x4");
    assert_eq!(parsed.quantity, 1);
}

#[test]
fn terminal_malformed_or_duplicate_directives_are_rejected() {
    for (file_name, expected) in [
        ("gear_x.stl", "quantity directive has no decimal digits"),
        ("gear_r.stl", "rotation directive has no decimal digits"),
        ("gear_s.stl", "scale directive has no decimal digits"),
        (
            "gear_x0.stl",
            "quantity directive must be greater than zero",
        ),
        ("gear_s0.stl", "scale_percent"),
        ("gear_x2_x3.stl", "duplicate quantity directive"),
        ("gear_r90_r180.stl", "duplicate rotation directive"),
        ("gear_s50_s75.stl", "duplicate scale directive"),
    ] {
        let error = parse_part_filename(file_name, ModelTransform::default()).unwrap_err();
        assert!(
            error.to_string().contains(expected),
            "file_name={file_name} error={error:#}"
        );
    }
}

#[test]
fn filename_directives_override_only_the_axis_they_mention() {
    let default = ModelTransform {
        model_rotation_degrees: 90,
        scale_percent: 50,
    };

    let parsed = parse_part_filename("gear_s75.stl", default).unwrap();

    assert_eq!(parsed.transform.model_rotation_degrees, 90);
    assert_eq!(parsed.transform.scale_percent, 75);
}

#[test]
fn discovery_uses_terminal_directives() {
    let temp = Builder::new().prefix("plater").tempdir().unwrap();
    let root = camino::Utf8PathBuf::from_path_buf(temp.path().to_path_buf()).unwrap();

    touch(&root.join("BTT_xSB_PCB_Mount.stl"));
    touch(&root.join("spring_r90_s50_x2.stl"));

    let parts = discover_set(&[root], &[], &[], ModelTransform::default()).unwrap();

    assert_eq!(parts[0].display_name, "BTT_xSB_PCB_Mount");
    assert_eq!(parts[0].quantity, 1);
    assert_eq!(parts[1].display_name, "spring");
    assert_eq!(parts[1].quantity, 2);
    assert_eq!(parts[1].transform.model_rotation_degrees, 90);
    assert_eq!(parts[1].transform.scale_percent, 50);
}

#[test]
fn manifest_preserves_line_order_repeats_and_line_quantities() {
    let temp = Builder::new().prefix("plater").tempdir().unwrap();
    let root = camino::Utf8PathBuf::from_path_buf(temp.path().to_path_buf()).unwrap();
    let parts_dir = root.join("parts");
    touch(&parts_dir.join("gear.stl"));
    touch(&parts_dir.join("lever_r90_s50.stl"));
    fs::write(
        root.join("parts.txt"),
        "parts/gear.stl 2\n\n# comment\nparts/lever_r90_s50.stl\nparts/gear.stl\n",
    )
    .unwrap();

    let parts =
        discover_manifest(&root.join("parts.txt"), &root, ModelTransform::default()).unwrap();

    assert_eq!(parts.len(), 3);
    assert_eq!(parts[0].display_name, "gear");
    assert_eq!(parts[0].quantity, 2);
    assert_eq!(parts[1].display_name, "lever");
    assert_eq!(parts[1].quantity, 1);
    assert_eq!(parts[1].transform.model_rotation_degrees, 90);
    assert_eq!(parts[1].transform.scale_percent, 50);
    assert_eq!(parts[2].display_name, "gear_2");
    assert_eq!(parts[2].quantity, 1);
}

#[test]
fn inline_manifest_preserves_order_repeats_quantities_and_directives() {
    let temp = Builder::new().prefix("plater").tempdir().unwrap();
    let root = camino::Utf8PathBuf::from_path_buf(temp.path().to_path_buf()).unwrap();
    touch(&root.join("parts/gear.stl"));
    touch(&root.join("parts/lever_r90_s50.stl"));
    let files = vec![
        "parts/gear.stl 2".to_owned(),
        "".to_owned(),
        "# comment".to_owned(),
        "parts/lever_r90_s50.stl".to_owned(),
        "parts/gear.stl".to_owned(),
    ];

    let parts = discover_inline_manifest(&files, &root, ModelTransform::default()).unwrap();

    assert_eq!(parts.len(), 3);
    assert_eq!(parts[0].display_name, "gear");
    assert_eq!(parts[0].quantity, 2);
    assert_eq!(parts[1].display_name, "lever");
    assert_eq!(parts[1].quantity, 1);
    assert_eq!(parts[1].transform.model_rotation_degrees, 90);
    assert_eq!(parts[1].transform.scale_percent, 50);
    assert_eq!(parts[2].display_name, "gear_2");
    assert_eq!(parts[2].quantity, 1);
}

#[test]
fn inline_manifest_errors_use_files_array_index() {
    let temp = Builder::new().prefix("plater").tempdir().unwrap();
    let root = camino::Utf8PathBuf::from_path_buf(temp.path().to_path_buf()).unwrap();
    let files = vec![
        "# comment".to_owned(),
        "".to_owned(),
        "parts/missing.stl".to_owned(),
    ];

    let error = discover_inline_manifest(&files, &root, ModelTransform::default()).unwrap_err();

    assert!(format!("{error:#}").contains("inline manifest entry 3"));
    assert!(format!("{error:#}").contains("parts/missing.stl"));
}

#[test]
fn inline_manifest_does_not_split_embedded_newlines() {
    let temp = Builder::new().prefix("plater").tempdir().unwrap();
    let root = camino::Utf8PathBuf::from_path_buf(temp.path().to_path_buf()).unwrap();
    touch(&root.join("parts/gear.stl"));
    touch(&root.join("parts/lever.stl"));
    for entry in [
        "parts/gear.stl\nparts/lever.stl",
        "parts/gear.stl\n2",
        "# comment\nparts/gear.stl",
    ] {
        let files = vec![entry.to_owned()];

        let error = discover_inline_manifest(&files, &root, ModelTransform::default()).unwrap_err();

        assert!(format!("{error:#}").contains("inline manifest entry 1"));
        assert!(format!("{error:#}").contains("embedded newline"));
    }
}

#[test]
fn inline_manifest_line_quantity_plus_filename_quantity_is_rejected() {
    let temp = Builder::new().prefix("plater").tempdir().unwrap();
    let root = camino::Utf8PathBuf::from_path_buf(temp.path().to_path_buf()).unwrap();
    touch(&root.join("gear_x4.stl"));
    let files = vec!["gear_x4.stl 2".to_owned()];

    let error = discover_inline_manifest(&files, &root, ModelTransform::default()).unwrap_err();

    assert!(format!("{error:#}").contains("inline manifest entry 1"));
    assert!(format!("{error:#}").contains("filename quantity"));
}

#[test]
fn inline_manifest_resolving_to_no_stl_files_is_rejected() {
    let temp = Builder::new().prefix("plater").tempdir().unwrap();
    let root = camino::Utf8PathBuf::from_path_buf(temp.path().to_path_buf()).unwrap();
    let files = vec!["".to_owned(), "# comment".to_owned()];

    let error = discover_inline_manifest(&files, &root, ModelTransform::default()).unwrap_err();

    assert!(format!("{error:#}").contains("inline manifest resolves to no STL files"));
}

#[test]
fn external_manifest_entries_resolve_from_project_config_dir() {
    let temp = Builder::new().prefix("plater").tempdir().unwrap();
    let root = camino::Utf8PathBuf::from_path_buf(temp.path().to_path_buf()).unwrap();
    let project_dir = root.join("prints/widget");
    let manifest_dir = project_dir.join("manifests");
    let stl_path = root.join("STLs/DirA/gear.stl");
    touch(&stl_path);
    fs::create_dir_all(&manifest_dir).unwrap();
    fs::write(manifest_dir.join("parts.txt"), "../../STLs/DirA/gear.stl\n").unwrap();

    let parts = discover_manifest(
        &manifest_dir.join("parts.txt"),
        &project_dir,
        ModelTransform::default(),
    )
    .unwrap();

    assert_eq!(parts.len(), 1);
    assert_eq!(parts[0].display_name, "gear");
    let expected =
        camino::Utf8PathBuf::from_path_buf(fs::canonicalize(&stl_path).unwrap()).unwrap();
    match &parts[0].source {
        plater_core::PartSource::Path(path) => assert_eq!(path, &expected),
    }
}

#[test]
fn manifest_filename_quantity_is_active_without_line_quantity() {
    let temp = Builder::new().prefix("plater").tempdir().unwrap();
    let root = camino::Utf8PathBuf::from_path_buf(temp.path().to_path_buf()).unwrap();
    touch(&root.join("gear_x4_r90.stl"));
    fs::write(root.join("parts.txt"), "gear_x4_r90.stl\n").unwrap();

    let parts =
        discover_manifest(&root.join("parts.txt"), &root, ModelTransform::default()).unwrap();

    assert_eq!(parts[0].display_name, "gear");
    assert_eq!(parts[0].quantity, 4);
    assert_eq!(parts[0].transform.model_rotation_degrees, 90);
}

#[test]
fn manifest_line_quantity_plus_filename_quantity_is_rejected() {
    let temp = Builder::new().prefix("plater").tempdir().unwrap();
    let root = camino::Utf8PathBuf::from_path_buf(temp.path().to_path_buf()).unwrap();
    touch(&root.join("gear_x4.stl"));
    fs::write(root.join("parts.txt"), "gear_x4.stl 2\n").unwrap();

    let error =
        discover_manifest(&root.join("parts.txt"), &root, ModelTransform::default()).unwrap_err();

    assert!(format!("{error:#}").contains("line 1"));
    assert!(format!("{error:#}").contains("filename quantity"));
}

#[test]
fn manifest_missing_entry_reports_line_and_resolved_path() {
    let temp = Builder::new().prefix("plater").tempdir().unwrap();
    let root = camino::Utf8PathBuf::from_path_buf(temp.path().to_path_buf()).unwrap();
    fs::write(root.join("parts.txt"), "parts/gear.stl two\n").unwrap();

    let error =
        discover_manifest(&root.join("parts.txt"), &root, ModelTransform::default()).unwrap_err();

    assert!(format!("{error:#}").contains("line 1"));
    assert!(format!("{error:#}").contains("parts/gear.stl two"));
}

#[test]
fn manifest_non_stl_entry_is_rejected_with_line_number() {
    let temp = Builder::new().prefix("plater").tempdir().unwrap();
    let root = camino::Utf8PathBuf::from_path_buf(temp.path().to_path_buf()).unwrap();
    fs::write(root.join("readme.txt"), "not stl").unwrap();
    fs::write(root.join("parts.txt"), "readme.txt\n").unwrap();

    let error =
        discover_manifest(&root.join("parts.txt"), &root, ModelTransform::default()).unwrap_err();

    assert!(format!("{error:#}").contains("line 1"));
    assert!(format!("{error:#}").contains("STL"));
}

#[test]
fn discovery_ignores_hidden_non_stl_and_excluded_files() {
    let temp = Builder::new().prefix("plater").tempdir().unwrap();
    let root = camino::Utf8PathBuf::from_path_buf(temp.path().to_path_buf()).unwrap();

    touch(&root.join("visible/gear_x2.stl"));
    touch(&root.join("visible/draft_gear.stl"));
    touch(&root.join(".hidden/gear.stl"));
    touch(&root.join("visible/.hidden.stl"));
    fs::write(root.join("visible/readme.txt"), b"ignored").unwrap();

    let parts = discover_set(
        &[root],
        &["gear".to_owned()],
        &["draft".to_owned()],
        ModelTransform::default(),
    )
    .unwrap();

    assert_eq!(parts.len(), 1);
    assert_eq!(parts[0].display_name, "gear");
    assert_eq!(parts[0].quantity, 2);
}

#[test]
fn explicitly_configured_hidden_root_is_honored() {
    let temp = Builder::new().prefix("plater").tempdir().unwrap();
    let root = camino::Utf8PathBuf::from_path_buf(temp.path().to_path_buf()).unwrap();

    touch(&root.join(".staging/gear.stl"));
    touch(&root.join(".staging/.ignored/hidden_gear.stl"));

    let parts = discover_set(
        &[root.join(".staging")],
        &[],
        &[],
        ModelTransform::default(),
    )
    .unwrap();

    assert_eq!(parts.len(), 1);
    assert_eq!(parts[0].display_name, "gear");
}

#[test]
fn duplicate_display_names_are_stable() {
    let temp = Builder::new().prefix("plater").tempdir().unwrap();
    let root = camino::Utf8PathBuf::from_path_buf(temp.path().to_path_buf()).unwrap();

    touch(&root.join("a/gear.stl"));
    touch(&root.join("b/gear.stl"));
    touch(&root.join("c/gear.stl"));

    let parts = discover_set(&[root], &[], &[], ModelTransform::default()).unwrap();

    assert_eq!(parts[0].display_name, "gear");
    assert_eq!(parts[1].display_name, "gear_2");
    assert_eq!(parts[2].display_name, "gear_3");
}

#[test]
fn generated_display_suffixes_do_not_collide_with_literal_names() {
    let temp = Builder::new().prefix("plater").tempdir().unwrap();
    let root = camino::Utf8PathBuf::from_path_buf(temp.path().to_path_buf()).unwrap();

    touch(&root.join("a/gear.stl"));
    touch(&root.join("b/gear.stl"));
    touch(&root.join("c/gear_2.stl"));

    let parts = discover_set(&[root], &[], &[], ModelTransform::default()).unwrap();

    assert_eq!(parts[0].display_name, "gear");
    assert_eq!(parts[1].display_name, "gear_3");
    assert_eq!(parts[2].display_name, "gear_2");
}

#[test]
fn duplicate_root_spellings_are_deduplicated_by_canonical_path() {
    let temp = Builder::new().prefix("plater").tempdir().unwrap();
    let root = camino::Utf8PathBuf::from_path_buf(temp.path().to_path_buf()).unwrap();
    let input = root.join("input");

    touch(&input.join("gear.stl"));

    let parts = discover_set(
        &[input.clone(), root.join("input/../input")],
        &[],
        &[],
        ModelTransform::default(),
    )
    .unwrap();

    assert_eq!(parts.len(), 1);
    assert_eq!(parts[0].display_name, "gear");
}

#[cfg(all(unix, not(target_os = "macos")))]
#[test]
fn non_utf8_non_stl_files_are_ignored() {
    let temp = Builder::new().prefix("plater").tempdir().unwrap();
    let root = camino::Utf8PathBuf::from_path_buf(temp.path().to_path_buf()).unwrap();

    touch(&root.join("gear.stl"));
    let invalid_name = OsString::from_vec(b"not-utf8-\xFF.txt".to_vec());
    fs::write(temp.path().join(invalid_name), b"ignored").unwrap();

    let parts = discover_set(&[root], &[], &[], ModelTransform::default()).unwrap();

    assert_eq!(parts.len(), 1);
    assert_eq!(parts[0].display_name, "gear");
}
