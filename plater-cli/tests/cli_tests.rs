use std::fs;

use assert_cmd::Command;
use predicates::prelude::*;
use tempfile::tempdir;

#[test]
fn dry_run_reports_discovery_and_validation_limits() {
    let temp = tempdir().unwrap();
    let input = temp.path().join("input");
    fs::create_dir_all(&input).unwrap();
    fs::write(input.join("gear_x2.stl"), b"solid empty\nendsolid empty\n").unwrap();

    let config = temp.path().join("prints.toml");
    fs::write(
        &config,
        format!(
            r#"
            [printers.mk4]
            bed = {{ x = 250, y = 210 }}

            [[sets]]
            name = "brackets"
            printer = "mk4"
            source = {{ type = "directories", directories = ["{}"] }}
            "#,
            input.display()
        ),
    )
    .unwrap();

    Command::cargo_bin("plater-rs")
        .unwrap()
        .arg(&config)
        .arg("--dry-run")
        .assert()
        .success()
        .stdout(predicate::str::contains("Set: brackets"))
        .stdout(predicate::str::contains("gear x2"))
        .stdout(predicate::str::contains("mesh loading was not validated"));
}

#[test]
fn selected_missing_set_is_actionable_error() {
    let temp = tempdir().unwrap();
    let config = temp.path().join("prints.toml");
    fs::write(
        &config,
        r#"
        [printers.mk4]
        bed = { x = 250, y = 210 }
        "#,
    )
    .unwrap();

    Command::cargo_bin("plater-rs")
        .unwrap()
        .arg(&config)
        .arg("--set")
        .arg("missing")
        .arg("--dry-run")
        .assert()
        .failure()
        .stderr(predicate::str::contains(
            "selected set was not found: missing",
        ));
}

#[test]
fn explicit_global_config_conflicts_with_no_global_config() {
    let temp = tempdir().unwrap();
    let config = temp.path().join("prints.toml");
    let global = temp.path().join("global.toml");
    fs::write(&config, "").unwrap();
    fs::write(&global, "").unwrap();

    Command::cargo_bin("plater-rs")
        .unwrap()
        .arg(&config)
        .arg("--config")
        .arg(&global)
        .arg("--no-global-config")
        .arg("--dry-run")
        .assert()
        .failure()
        .stdout(predicate::str::is_empty())
        .stderr(predicate::str::contains("cannot be used with"));
}

#[test]
fn relative_source_directories_resolve_from_project_config_dir() {
    let project = tempdir().unwrap();
    let cwd = tempdir().unwrap();
    let input = project.path().join("input");
    fs::create_dir_all(&input).unwrap();
    fs::write(input.join("gear.stl"), b"solid empty\nendsolid empty\n").unwrap();

    let config = project.path().join("prints.toml");
    fs::write(
        &config,
        r#"
        [printers.mk4]
        bed = { x = 250, y = 210 }

        [[sets]]
        name = "relative"
        printer = "mk4"
        source = { type = "directories", directories = ["./input"] }
        "#,
    )
    .unwrap();

    Command::cargo_bin("plater-rs")
        .unwrap()
        .current_dir(cwd.path())
        .arg(&config)
        .arg("--dry-run")
        .assert()
        .success()
        .stdout(predicate::str::contains("Set: relative"))
        .stdout(predicate::str::contains("gear x1"));
}
