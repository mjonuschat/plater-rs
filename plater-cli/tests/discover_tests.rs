use std::fs;

use camino::Utf8Path;
use plater_cli::discover::{MAX_QUANTITY, discover_set, parse_quantity_directive};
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
fn quantity_directive_is_strict_and_case_sensitive() {
    assert_eq!(parse_quantity_directive("gear_x12.stl").unwrap(), 12);
    assert_eq!(parse_quantity_directive("gear.stl").unwrap(), 1);
    assert_eq!(parse_quantity_directive("gear_X12.stl").unwrap(), 1);
    assert_eq!(
        parse_quantity_directive("BTT_xSB_PCB_Mount.stl").unwrap(),
        1
    );
    assert!(
        parse_quantity_directive("gear_x0.stl")
            .unwrap_err()
            .to_string()
            .contains("greater than zero")
    );
    assert!(
        parse_quantity_directive("gear_x.stl")
            .unwrap_err()
            .to_string()
            .contains("no decimal digits")
    );
    assert!(
        parse_quantity_directive("gear_x2_spare_x3.stl")
            .unwrap_err()
            .to_string()
            .contains("multiple")
    );
    let too_large = format!("gear_x{}.stl", MAX_QUANTITY + 1);
    assert!(
        parse_quantity_directive(&too_large)
            .unwrap_err()
            .to_string()
            .contains("exceeds maximum")
    );
}

#[test]
fn middle_x_text_is_not_a_quantity_directive() {
    let temp = Builder::new().prefix("plater").tempdir().unwrap();
    let root = camino::Utf8PathBuf::from_path_buf(temp.path().to_path_buf()).unwrap();

    touch(&root.join("BTT_xSB_PCB_Mount.stl"));
    touch(&root.join("spring_x2.stl"));

    let parts = discover_set(&[root], &[], &[]).unwrap();

    assert_eq!(parts[0].display_name, "BTT_xSB_PCB_Mount");
    assert_eq!(parts[0].quantity, 1);
    assert_eq!(parts[1].display_name, "spring");
    assert_eq!(parts[1].quantity, 2);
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

    let parts = discover_set(&[root], &["gear".to_owned()], &["draft".to_owned()]).unwrap();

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

    let parts = discover_set(&[root.join(".staging")], &[], &[]).unwrap();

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

    let parts = discover_set(&[root], &[], &[]).unwrap();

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

    let parts = discover_set(&[root], &[], &[]).unwrap();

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

    let parts = discover_set(&[input.clone(), root.join("input/../input")], &[], &[]).unwrap();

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

    let parts = discover_set(&[root], &[], &[]).unwrap();

    assert_eq!(parts.len(), 1);
    assert_eq!(parts[0].display_name, "gear");
}
