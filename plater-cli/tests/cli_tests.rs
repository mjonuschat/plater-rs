use std::fs;
use std::io::Read;

use assert_cmd::Command;
use predicates::prelude::*;
use tempfile::tempdir;
use zip::ZipArchive;

fn read_zip_entry(path: &std::path::Path, name: &str) -> String {
    let file = std::fs::File::open(path).unwrap();
    let mut archive = ZipArchive::new(file).unwrap();
    let mut content = String::new();
    archive
        .by_name(name)
        .unwrap()
        .read_to_string(&mut content)
        .unwrap();
    content
}

fn model_vertices(model: &str) -> Vec<(f64, f64, f64)> {
    model
        .lines()
        .filter(|line| line.trim_start().starts_with("<vertex "))
        .map(|line| {
            (
                xml_attr(line, "x").parse::<f64>().unwrap(),
                xml_attr(line, "y").parse::<f64>().unwrap(),
                xml_attr(line, "z").parse::<f64>().unwrap(),
            )
        })
        .collect()
}

fn xml_attr<'a>(line: &'a str, name: &str) -> &'a str {
    let needle = format!("{name}=\"");
    let start = line.find(&needle).unwrap() + needle.len();
    let rest = &line[start..];
    &rest[..rest.find('"').unwrap()]
}

fn assert_contains_vertex(vertices: &[(f64, f64, f64)], expected: (f64, f64, f64)) {
    assert!(
        vertices.iter().any(|actual| {
            (actual.0 - expected.0).abs() < 0.000_1
                && (actual.1 - expected.1).abs() < 0.000_1
                && (actual.2 - expected.2).abs() < 0.000_1
        }),
        "missing vertex near {expected:?}; vertices={vertices:?}"
    );
}

fn component_transforms(model: &str) -> Vec<Vec<f64>> {
    model
        .lines()
        .filter(|line| {
            let trimmed = line.trim_start();
            (trimmed.starts_with("<component ") || trimmed.starts_with("<item "))
                && trimmed.contains("transform=\"")
        })
        .map(|line| {
            xml_attr(line, "transform")
                .split_whitespace()
                .map(|value| value.parse::<f64>().unwrap())
                .collect()
        })
        .collect()
}

fn write_square_stl(path: &std::path::Path) {
    fs::write(
        path,
        "solid square\n\
         facet normal 0 0 1\n outer loop\n vertex 0 0 0\n vertex 10 0 0\n vertex 10 10 0\n endloop\n endfacet\n\
         facet normal 0 0 1\n outer loop\n vertex 0 0 0\n vertex 10 10 0\n vertex 0 10 0\n endloop\n endfacet\n\
         endsolid square\n",
    )
    .unwrap();
}

#[test]
fn version_flag_prints_package_version() {
    Command::cargo_bin("plater-rs")
        .unwrap()
        .arg("--version")
        .assert()
        .success()
        .stdout(predicate::str::contains(env!("CARGO_PKG_VERSION")))
        .stderr(predicate::str::is_empty());
}

#[test]
fn dry_run_reports_discovered_parts() {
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
        .stdout(predicate::str::contains("Printer: mk4"))
        .stdout(predicate::str::contains("gear x2"));
}

#[test]
fn dry_run_reports_manifest_parts_in_manifest_order() {
    let temp = tempdir().unwrap();
    let parts = temp.path().join("parts");
    fs::create_dir_all(&parts).unwrap();
    fs::write(parts.join("a.stl"), b"solid empty\nendsolid empty\n").unwrap();
    fs::write(parts.join("b_x2.stl"), b"solid empty\nendsolid empty\n").unwrap();
    fs::write(
        temp.path().join("manifest.txt"),
        "parts/b_x2.stl\nparts/a.stl 3\n",
    )
    .unwrap();

    let config = temp.path().join("prints.toml");
    fs::write(
        &config,
        r#"
        [[sets]]
        name = "listed"
        source = { type = "manifest", path = "./manifest.txt" }
        "#,
    )
    .unwrap();

    Command::cargo_bin("plater-rs")
        .unwrap()
        .arg(&config)
        .arg("--dry-run")
        .assert()
        .success()
        .stdout(predicate::str::contains("Set: listed"))
        .stdout(predicate::str::contains("Printer: default"))
        .stdout(predicate::str::contains("b x2"))
        .stdout(predicate::str::contains("a x3"));
}

#[test]
fn dry_run_external_manifest_entries_resolve_from_project_config_dir() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    let project_dir = root.join("prints/widget");
    let manifest_dir = project_dir.join("manifests");
    let stls = root.join("STLs/DirA");
    fs::create_dir_all(&manifest_dir).unwrap();
    fs::create_dir_all(&stls).unwrap();
    fs::write(stls.join("b_x2.stl"), b"solid empty\nendsolid empty\n").unwrap();
    fs::write(stls.join("a.stl"), b"solid empty\nendsolid empty\n").unwrap();
    fs::write(
        manifest_dir.join("manifest.txt"),
        "../../STLs/DirA/b_x2.stl\n../../STLs/DirA/a.stl 3\n",
    )
    .unwrap();

    let config = project_dir.join("prints.toml");
    fs::write(
        &config,
        r#"
        [[sets]]
        name = "listed"
        source = { type = "manifest", path = "./manifests/manifest.txt" }
        "#,
    )
    .unwrap();

    Command::cargo_bin("plater-rs")
        .unwrap()
        .arg(&config)
        .arg("--dry-run")
        .assert()
        .success()
        .stdout(predicate::str::contains("Set: listed"))
        .stdout(predicate::str::contains("b x2"))
        .stdout(predicate::str::contains("a x3"));
}

#[test]
fn dry_run_reports_inline_manifest_parts() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    let project_dir = root.join("prints/widget");
    let stls = root.join("STLs/DirA");
    fs::create_dir_all(&project_dir).unwrap();
    fs::create_dir_all(&stls).unwrap();
    fs::write(stls.join("b_x2.stl"), b"solid empty\nendsolid empty\n").unwrap();
    fs::write(stls.join("a.stl"), b"solid empty\nendsolid empty\n").unwrap();

    let config = project_dir.join("prints.toml");
    fs::write(
        &config,
        r#"
        [[sets]]
        name = "inline"
        source = { type = "manifest", files = [
            "../../STLs/DirA/b_x2.stl",
            "../../STLs/DirA/a.stl 3",
        ] }
        "#,
    )
    .unwrap();

    Command::cargo_bin("plater-rs")
        .unwrap()
        .arg(&config)
        .arg("--dry-run")
        .assert()
        .success()
        .stdout(predicate::str::contains("Set: inline"))
        .stdout(predicate::str::contains("b x2"))
        .stdout(predicate::str::contains("a x3"));
}

#[test]
fn omitted_project_config_uses_single_conventional_file_in_cwd() {
    let temp = tempdir().unwrap();
    let input = temp.path().join("input");
    fs::create_dir_all(&input).unwrap();
    fs::write(input.join("gear.stl"), b"solid empty\nendsolid empty\n").unwrap();
    fs::write(
        temp.path().join("prints.toml"),
        format!(
            r#"
            [[sets]]
            name = "listed"
            source = {{ type = "directories", directories = ["{}"] }}
            "#,
            input.display()
        ),
    )
    .unwrap();

    Command::cargo_bin("plater-rs")
        .unwrap()
        .current_dir(temp.path())
        .arg("--dry-run")
        .assert()
        .success()
        .stdout(predicate::str::contains("Set: listed"));
}

#[test]
fn omitted_project_config_errors_when_none_or_both_exist() {
    let none = tempdir().unwrap();
    Command::cargo_bin("plater-rs")
        .unwrap()
        .current_dir(none.path())
        .arg("--dry-run")
        .assert()
        .failure()
        .stderr(predicate::str::contains(
            "PROJECT_CONFIG was not provided and neither plater.toml nor prints.toml exists",
        ));

    let both = tempdir().unwrap();
    fs::write(both.path().join("plater.toml"), "").unwrap();
    fs::write(both.path().join("prints.toml"), "").unwrap();
    Command::cargo_bin("plater-rs")
        .unwrap()
        .current_dir(both.path())
        .arg("--dry-run")
        .assert()
        .failure()
        .stderr(predicate::str::contains(
            "PROJECT_CONFIG was not provided and both plater.toml and prints.toml exist",
        ));
}

#[test]
fn completions_subcommand_writes_shell_script_without_config() {
    Command::cargo_bin("plater-rs")
        .unwrap()
        .args(["completions", "bash"])
        .assert()
        .success()
        .stdout(predicate::str::contains("plater-rs"))
        .stderr(predicate::str::is_empty());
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
fn threads_zero_is_rejected() {
    let temp = tempdir().unwrap();
    let config = temp.path().join("prints.toml");
    fs::write(&config, "").unwrap();

    Command::cargo_bin("plater-rs")
        .unwrap()
        .arg(&config)
        .arg("--threads")
        .arg("0")
        .arg("--dry-run")
        .assert()
        .failure()
        .stderr(predicate::str::contains("invalid value"));
}

#[test]
fn concurrency_zero_is_rejected() {
    let temp = tempdir().unwrap();
    let config = temp.path().join("prints.toml");
    fs::write(&config, "").unwrap();

    Command::cargo_bin("plater-rs")
        .unwrap()
        .arg(&config)
        .arg("--concurrency")
        .arg("0")
        .arg("--dry-run")
        .assert()
        .failure()
        .stderr(predicate::str::contains("invalid value"));
}

#[test]
fn dry_run_rejects_placement_report() {
    let temp = tempdir().unwrap();
    let config = temp.path().join("prints.toml");
    fs::write(&config, "").unwrap();

    Command::cargo_bin("plater-rs")
        .unwrap()
        .arg(&config)
        .arg("--dry-run")
        .arg("--placement-report")
        .assert()
        .failure()
        .stderr(predicate::str::contains(
            "--placement-report cannot be used with --dry-run",
        ));
}

#[test]
fn placement_report_rejects_path_like_filename() {
    let temp = tempdir().unwrap();
    let config = temp.path().join("prints.toml");
    fs::write(&config, "").unwrap();

    for name in ["../report.json", "nested/report.json", "report.json/"] {
        Command::cargo_bin("plater-rs")
            .unwrap()
            .arg(&config)
            .arg(format!("--placement-report={name}"))
            .assert()
            .failure()
            .stderr(predicate::str::contains(
                "placement report filename must be a plain filename",
            ));
    }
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

#[test]
fn full_run_defaults_to_multibed_project_file() {
    let temp = tempdir().unwrap();
    let input = temp.path().join("input");
    let output = temp.path().join("output");
    fs::create_dir_all(&input).unwrap();
    fs::write(
        input.join("square.stl"),
        "solid square\n\
         facet normal 0 0 1\n outer loop\n vertex 0 0 0\n vertex 10 0 0\n vertex 10 10 0\n endloop\n endfacet\n\
         facet normal 0 0 1\n outer loop\n vertex 0 0 0\n vertex 10 10 0\n vertex 0 10 0\n endloop\n endfacet\n\
         endsolid square\n",
    )
    .unwrap();

    let config = temp.path().join("prints.toml");
    fs::write(
        &config,
        format!(
            r#"
            [printers.mk4]
            bed = {{ x = 25, y = 15 }}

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
        .arg("--output-dir")
        .arg(&output)
        .assert()
        .success()
        .stdout(predicate::str::contains("Wrote 1 plate"));

    assert!(output.join("mk4/brackets.3mf").exists());
    assert!(!output.join("mk4/brackets/plate_001.3mf").exists());
}

#[test]
fn full_run_prints_progress_to_stderr() {
    let temp = tempdir().unwrap();
    let input = temp.path().join("input");
    let output = temp.path().join("output");
    fs::create_dir_all(&input).unwrap();
    fs::write(
        input.join("square.stl"),
        "solid square\n\
         facet normal 0 0 1\n outer loop\n vertex 0 0 0\n vertex 10 0 0\n vertex 10 10 0\n endloop\n endfacet\n\
         facet normal 0 0 1\n outer loop\n vertex 0 0 0\n vertex 10 10 0\n vertex 0 10 0\n endloop\n endfacet\n\
         endsolid square\n",
    )
    .unwrap();

    let config = temp.path().join("prints.toml");
    fs::write(
        &config,
        format!(
            r#"
            [printers.mk4]
            bed = {{ x = 25, y = 15 }}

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
        .arg("--output-dir")
        .arg(&output)
        .assert()
        .success()
        .stdout(predicate::str::contains("Wrote 1 plate"))
        .stderr(predicate::str::contains(
            "Set brackets: 1 files, 1 instances",
        ))
        .stderr(predicate::str::contains(
            "Set brackets: [1/1] Prepared square",
        ))
        .stderr(predicate::str::contains(
            "Set brackets: Packing 1 instances",
        ))
        .stderr(predicate::str::contains(
            "Set brackets: [1/1] Placing square",
        ))
        .stderr(predicate::str::contains("Writing "))
        .stderr(predicate::str::contains("Set brackets completed"))
        .stderr(predicate::str::contains("Completed in"));
}

#[test]
fn quiet_suppresses_progress_but_keeps_errors() {
    let temp = tempdir().unwrap();
    let input = temp.path().join("input");
    let output = temp.path().join("output");
    fs::create_dir_all(&input).unwrap();
    write_square_stl(&input.join("square.stl"));

    let config = temp.path().join("prints.toml");
    fs::write(
        &config,
        format!(
            r#"
            [printers.mk4]
            bed = {{ x = 25, y = 25 }}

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
        .arg("--output-dir")
        .arg(&output)
        .arg("--quiet")
        .assert()
        .success()
        .stdout(predicate::str::contains("Wrote 1 plate"))
        .stderr(predicate::str::is_empty());

    Command::cargo_bin("plater-rs")
        .unwrap()
        .arg(&config)
        .arg("--output-dir")
        .arg(&output)
        .arg("--quiet")
        .assert()
        .failure()
        .code(3)
        .stderr(predicate::str::contains("output path already exists"));
}

#[test]
fn placement_report_writes_default_json_report() {
    let temp = tempdir().unwrap();
    let input = temp.path().join("input");
    let output = temp.path().join("output");
    fs::create_dir_all(&input).unwrap();
    write_square_stl(&input.join("square_x2.stl"));

    let config = temp.path().join("prints.toml");
    fs::write(
        &config,
        format!(
            r#"
            [printers.mk4]
            bed = {{ x = 50, y = 50 }}
            margin = 5
            keep_out_zones = [{{ left = 40, bottom = 40, right = 45, top = 45 }}]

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
        .arg("--output-dir")
        .arg(&output)
        .arg("--threads")
        .arg("1")
        .arg("--placement-report")
        .assert()
        .success();

    let value: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(output.join("report.json")).unwrap()).unwrap();
    assert_eq!(value["run"]["tool_version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(value["run"]["thread_count"], 1);
    assert_eq!(value["run"]["selected_sets"][0], "brackets");
    assert_eq!(value["sets"][0]["source_kind"], "directories");
    assert_eq!(value["sets"][0]["usable_rect"]["left_mm"], 5.0);
    assert_eq!(value["sets"][0]["usable_rect"]["bottom_mm"], 5.0);
    assert_eq!(value["sets"][0]["usable_rect"]["right_mm"], 45.0);
    assert_eq!(value["sets"][0]["usable_rect"]["top_mm"], 45.0);
    assert_eq!(value["sets"][0]["keep_out_zones"][0]["left_mm"], 40.0);
    assert_eq!(
        value["sets"][0]["plates"][0]["instances"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let first_instance = &value["sets"][0]["plates"][0]["instances"][0];
    assert!(first_instance["x_mm"].as_f64().unwrap() >= 5.0);
    assert!(first_instance["y_mm"].as_f64().unwrap() >= 5.0);
    assert_eq!(
        value["sets"][0]["plates"][0]["instances"][1]["quantity_index"],
        2
    );
}

#[test]
fn full_run_honors_printer_margin_and_reports_final_coordinates() {
    let temp = tempdir().unwrap();
    let input = temp.path().join("input");
    let output = temp.path().join("output");
    fs::create_dir_all(&input).unwrap();
    write_square_stl(&input.join("square.stl"));

    let config = temp.path().join("prints.toml");
    fs::write(
        &config,
        format!(
            r#"
            [defaults]
            output_dir = "{}"

            [printers.mk4]
            bed = {{ x = 80, y = 80 }}
            margin = 10

            [[sets]]
            name = "brackets"
            printer = "mk4"
            source = {{ type = "directories", directories = ["{}"] }}
            "#,
            output.display(),
            input.display()
        ),
    )
    .unwrap();

    Command::cargo_bin("plater-rs")
        .unwrap()
        .arg(&config)
        .arg("--placement-report")
        .assert()
        .success();

    let report: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(output.join("report.json")).unwrap()).unwrap();
    assert_eq!(report["sets"][0]["usable_rect"]["left_mm"], 10.0);
    assert_eq!(report["sets"][0]["usable_rect"]["right_mm"], 70.0);
    let instance = &report["sets"][0]["plates"][0]["instances"][0];
    let x = instance["x_mm"].as_f64().unwrap();
    let y = instance["y_mm"].as_f64().unwrap();
    assert!(x > 34.9 && x < 35.1, "unexpected centered x: {x}");
    assert!(y > 34.9 && y < 35.1, "unexpected centered y: {y}");

    let model = read_zip_entry(&output.join("mk4/brackets.3mf"), "3D/3dmodel.model");
    let transforms = component_transforms(&model);
    assert_eq!(transforms.len(), 1);
    assert!((transforms[0][9] - x).abs() < 0.000_1);
    assert!((transforms[0][10] - y).abs() < 0.000_1);
}

#[test]
fn full_run_warns_when_keep_out_blocks_centering() {
    let temp = tempdir().unwrap();
    let input = temp.path().join("input");
    let output = temp.path().join("output");
    fs::create_dir_all(&input).unwrap();
    write_square_stl(&input.join("square.stl"));

    let config = temp.path().join("prints.toml");
    fs::write(
        &config,
        format!(
            r#"
            [defaults]
            output_dir = "{}"

            [printers.mk4]
            bed = {{ x = 60, y = 60 }}
            keep_out_zones = [{{ left = 20, bottom = 20, right = 40, top = 40 }}]

            [[sets]]
            name = "brackets"
            printer = "mk4"
            source = {{ type = "directories", directories = ["{}"] }}
            "#,
            output.display(),
            input.display()
        ),
    )
    .unwrap();

    Command::cargo_bin("plater-rs")
        .unwrap()
        .arg(&config)
        .arg("--placement-report")
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "centering was skipped because a keep-out zone blocks",
        ));

    let report: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(output.join("report.json")).unwrap()).unwrap();
    assert_eq!(
        report["sets"][0]["warnings"][0],
        "plate 1 centering was skipped because a keep-out zone blocks the centered position"
    );
    let instance = &report["sets"][0]["plates"][0]["instances"][0];
    let x = instance["x_mm"].as_f64().unwrap();
    let y = instance["y_mm"].as_f64().unwrap();
    assert!(
        !(20.0..=40.0).contains(&x) || !(20.0..=40.0).contains(&y),
        "fallback placement should avoid central keep-out, got ({x}, {y})"
    );
    assert!(
        !(x > 24.9 && x < 25.1 && y > 24.9 && y < 25.1),
        "fallback placement should not use blocked centered target"
    );
}

#[test]
fn placement_report_writes_csv_with_custom_literal_filename() {
    let temp = tempdir().unwrap();
    let input = temp.path().join("input");
    let output = temp.path().join("output");
    fs::create_dir_all(&input).unwrap();
    write_square_stl(&input.join("square.stl"));

    let config = temp.path().join("prints.toml");
    fs::write(
        &config,
        format!(
            r#"
            [printers.mk4]
            bed = {{ x = 50, y = 50 }}
            margin = 5
            keep_out_zones = [{{ left = 40, bottom = 40, right = 45, top = 45 }}]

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
        .arg("--output-dir")
        .arg(&output)
        .arg("--placement-report")
        .arg("custom.csv")
        .assert()
        .success();

    assert!(output.join("custom.csv").exists());
    let mut reader = csv::Reader::from_path(output.join("custom.csv")).unwrap();
    let headers = reader.headers().unwrap().clone();
    let rows = reader
        .records()
        .collect::<std::result::Result<Vec<_>, _>>()
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert!(headers.iter().any(|header| header == "rotation_degrees"));
    for header in [
        "usable_left_mm",
        "usable_bottom_mm",
        "usable_right_mm",
        "usable_top_mm",
        "keep_out_zones",
        "x_mm",
        "y_mm",
    ] {
        assert!(headers.iter().any(|actual| actual == header));
    }
    let row = &rows[0];
    let field = |name: &str| {
        let index = headers.iter().position(|header| header == name).unwrap();
        &row[index]
    };
    assert_eq!(field("usable_left_mm"), "5.0");
    assert_eq!(field("usable_bottom_mm"), "5.0");
    assert_eq!(field("usable_right_mm"), "45.0");
    assert_eq!(field("usable_top_mm"), "45.0");
    assert_eq!(field("keep_out_zones"), "40,40,45,45");
    assert!(field("x_mm").parse::<f64>().unwrap() >= 5.0);
    assert!(field("y_mm").parse::<f64>().unwrap() >= 5.0);
}

#[test]
fn placement_report_format_is_inferred_from_extension() {
    let temp = tempdir().unwrap();
    let input = temp.path().join("input");
    let output = temp.path().join("output");
    fs::create_dir_all(&input).unwrap();
    write_square_stl(&input.join("square.stl"));

    let config = temp.path().join("prints.toml");
    fs::write(
        &config,
        format!(
            r#"
            [printers.mk4]
            bed = {{ x = 50, y = 50 }}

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
        .arg("--output-dir")
        .arg(&output)
        .args(["--placement-report", "placements.JSON"])
        .assert()
        .success();
    assert!(output.join("placements.JSON").exists());

    Command::cargo_bin("plater-rs")
        .unwrap()
        .arg(&config)
        .arg("--output-dir")
        .arg(&output)
        .args(["--placement-report", "placements.txt"])
        .assert()
        .failure()
        .stderr(predicate::str::contains(
            "placement report filename must end in .json or .csv",
        ));
}

#[test]
fn placement_report_space_form_treats_next_token_as_report_name() {
    let temp = tempdir().unwrap();
    fs::write(temp.path().join("prints.toml"), "").unwrap();

    Command::cargo_bin("plater-rs")
        .unwrap()
        .current_dir(temp.path())
        .args(["--placement-report", "someconfig.toml"])
        .assert()
        .failure()
        .stderr(predicate::str::contains(
            "placement report filename must end in .json or .csv: someconfig.toml",
        ));
}

#[test]
fn placement_report_collision_fails_before_discovery() {
    let temp = tempdir().unwrap();
    let output = temp.path().join("output");
    fs::create_dir_all(&output).unwrap();
    fs::write(output.join("report.json"), b"old").unwrap();

    let config = temp.path().join("prints.toml");
    fs::write(
        &config,
        r#"
        [[sets]]
        name = "missing-source"
        source = { type = "directories", directories = ["./does-not-exist"] }
        "#,
    )
    .unwrap();

    Command::cargo_bin("plater-rs")
        .unwrap()
        .arg(&config)
        .arg("--output-dir")
        .arg(&output)
        .arg("--placement-report")
        .assert()
        .failure()
        .stderr(predicate::str::contains(
            "placement report path already exists",
        ));
}

#[test]
fn runtime_errors_use_distinct_exit_codes() {
    let temp = tempdir().unwrap();
    let output = temp.path().join("output");
    fs::create_dir_all(&output).unwrap();
    fs::write(output.join("report.json"), b"old").unwrap();
    let config = temp.path().join("prints.toml");
    fs::write(
        &config,
        r#"
        [[sets]]
        name = "missing-source"
        source = { type = "directories", directories = ["./does-not-exist"] }
        "#,
    )
    .unwrap();

    Command::cargo_bin("plater-rs")
        .unwrap()
        .arg(&config)
        .arg("--output-dir")
        .arg(&output)
        .arg("--placement-report")
        .assert()
        .failure()
        .code(3)
        .stderr(predicate::str::contains(
            "placement report path already exists",
        ));

    Command::cargo_bin("plater-rs")
        .unwrap()
        .arg(&config)
        .arg("--dry-run")
        .assert()
        .failure()
        .code(2)
        .stderr(predicate::str::contains(
            "source directory is missing or unreadable",
        ));
}

#[test]
fn part_does_not_fit_exits_as_packing_failure() {
    let temp = tempdir().unwrap();
    let input = temp.path().join("input");
    fs::create_dir_all(&input).unwrap();
    write_square_stl(&input.join("square.stl"));
    let config = temp.path().join("prints.toml");
    fs::write(
        &config,
        format!(
            r#"
            [printers.tiny]
            bed = {{ x = 5, y = 5 }}

            [[sets]]
            name = "too-big"
            printer = "tiny"
            source = {{ type = "directories", directories = ["{}"] }}
            "#,
            input.display()
        ),
    )
    .unwrap();

    Command::cargo_bin("plater-rs")
        .unwrap()
        .arg(&config)
        .assert()
        .failure()
        .code(1)
        .stderr(predicate::str::contains("failed to pack set too-big"));
}

#[test]
fn placement_report_overwrite_replaces_existing_report() {
    let temp = tempdir().unwrap();
    let input = temp.path().join("input");
    let output = temp.path().join("output");
    fs::create_dir_all(&input).unwrap();
    fs::create_dir_all(&output).unwrap();
    write_square_stl(&input.join("square.stl"));
    fs::write(output.join("report.json"), b"old").unwrap();

    let config = temp.path().join("prints.toml");
    fs::write(
        &config,
        format!(
            r#"
            [printers.mk4]
            bed = {{ x = 25, y = 25 }}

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
        .arg("--output-dir")
        .arg(&output)
        .arg("--placement-report")
        .arg("--overwrite")
        .assert()
        .success();

    assert!(
        fs::read_to_string(output.join("report.json"))
            .unwrap()
            .contains("\"sets\"")
    );
}

#[test]
fn clean_output_does_not_remove_placement_report() {
    let temp = tempdir().unwrap();
    let input = temp.path().join("input");
    let output = temp.path().join("output");
    fs::create_dir_all(&input).unwrap();
    fs::create_dir_all(output.join("mk4")).unwrap();
    write_square_stl(&input.join("square.stl"));
    fs::write(output.join("report.json"), b"keep").unwrap();

    let config = temp.path().join("prints.toml");
    fs::write(
        &config,
        format!(
            r#"
            [printers.mk4]
            bed = {{ x = 25, y = 25 }}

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
        .arg("--output-dir")
        .arg(&output)
        .arg("--clean-output")
        .assert()
        .success();

    assert_eq!(fs::read(output.join("report.json")).unwrap(), b"keep");
}

#[test]
fn concurrency_two_writes_outputs_and_report_in_config_order() {
    let temp = tempdir().unwrap();
    let input_a = temp.path().join("input_a");
    let input_b = temp.path().join("input_b");
    let output = temp.path().join("output");
    fs::create_dir_all(&input_a).unwrap();
    fs::create_dir_all(&input_b).unwrap();
    write_square_stl(&input_a.join("a.stl"));
    write_square_stl(&input_b.join("b.stl"));

    let config = temp.path().join("prints.toml");
    fs::write(
        &config,
        format!(
            r#"
            [printers.mk4]
            bed = {{ x = 25, y = 25 }}

            [[sets]]
            name = "first"
            printer = "mk4"
            source = {{ type = "directories", directories = ["{}"] }}

            [[sets]]
            name = "second"
            printer = "mk4"
            source = {{ type = "directories", directories = ["{}"] }}
            "#,
            input_a.display(),
            input_b.display()
        ),
    )
    .unwrap();

    Command::cargo_bin("plater-rs")
        .unwrap()
        .arg(&config)
        .arg("--output-dir")
        .arg(&output)
        .arg("--concurrency")
        .arg("2")
        .arg("--placement-report")
        .assert()
        .success()
        .stderr(predicate::str::contains("Set first:"))
        .stderr(predicate::str::contains("Set second:"));

    assert!(output.join("mk4/first.3mf").exists());
    assert!(output.join("mk4/second.3mf").exists());

    let value: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(output.join("report.json")).unwrap()).unwrap();
    assert_eq!(value["sets"][0]["name"], "first");
    assert_eq!(value["sets"][1]["name"], "second");
}

#[test]
fn parallel_pack_failure_reports_lowest_config_index_and_writes_nothing() {
    let temp = tempdir().unwrap();
    let input_ok = temp.path().join("input_ok");
    let input_big = temp.path().join("input_big");
    let output = temp.path().join("output");
    fs::create_dir_all(&input_ok).unwrap();
    fs::create_dir_all(&input_big).unwrap();
    write_square_stl(&input_ok.join("ok.stl"));
    write_square_stl(&input_big.join("too_big.stl"));

    let config = temp.path().join("prints.toml");
    fs::write(
        &config,
        format!(
            r#"
            [printers.tiny]
            bed = {{ x = 5, y = 5 }}

            [printers.mk4]
            bed = {{ x = 25, y = 25 }}

            [[sets]]
            name = "fails-first"
            printer = "tiny"
            source = {{ type = "directories", directories = ["{}"] }}

            [[sets]]
            name = "would-succeed"
            printer = "mk4"
            source = {{ type = "directories", directories = ["{}"] }}
            "#,
            input_big.display(),
            input_ok.display()
        ),
    )
    .unwrap();

    Command::cargo_bin("plater-rs")
        .unwrap()
        .arg(&config)
        .arg("--output-dir")
        .arg(&output)
        .arg("--concurrency")
        .arg("2")
        .arg("--placement-report")
        .assert()
        .failure()
        .stderr(predicate::str::contains("failed to pack set fails-first"));

    assert!(!output.join("mk4/would-succeed.3mf").exists());
    assert!(!output.join("report.json").exists());
}

#[test]
fn keep_going_writes_successful_sets_and_reports_failures_in_json() {
    let temp = tempdir().unwrap();
    let input_ok = temp.path().join("ok");
    let input_bad = temp.path().join("bad");
    let output = temp.path().join("output");
    fs::create_dir_all(&input_ok).unwrap();
    fs::create_dir_all(&input_bad).unwrap();
    write_square_stl(&input_ok.join("ok.stl"));
    write_square_stl(&input_bad.join("too_big.stl"));

    let config = temp.path().join("prints.toml");
    fs::write(
        &config,
        format!(
            r#"
            [printers.mk4]
            bed = {{ x = 30, y = 30 }}

            [printers.tiny]
            bed = {{ x = 5, y = 5 }}

            [[sets]]
            name = "ok"
            printer = "mk4"
            source = {{ type = "directories", directories = ["{}"] }}

            [[sets]]
            name = "bad"
            printer = "tiny"
            source = {{ type = "directories", directories = ["{}"] }}
            "#,
            input_ok.display(),
            input_bad.display()
        ),
    )
    .unwrap();

    Command::cargo_bin("plater-rs")
        .unwrap()
        .arg(&config)
        .arg("--output-dir")
        .arg(&output)
        .arg("--keep-going")
        .arg("--placement-report")
        .assert()
        .failure()
        .code(1)
        .stdout(predicate::str::contains("Wrote 1 plate"))
        .stderr(predicate::str::contains("Set bad failed"));

    assert!(output.join("mk4/ok.3mf").exists());
    assert!(!output.join("tiny/bad.3mf").exists());

    let report: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(output.join("report.json")).unwrap()).unwrap();
    assert_eq!(report["sets"][0]["name"], "ok");
    assert_eq!(report["sets"][0]["status"], "success");
    assert_eq!(report["sets"][1]["name"], "bad");
    assert_eq!(report["sets"][1]["status"], "failed");
    assert_eq!(report["sets"][1]["error"]["kind"], "packing");
    assert!(
        report["sets"][1]["error"]["message"]
            .as_str()
            .unwrap()
            .contains("failed to pack set bad")
    );
}

#[test]
fn keep_going_csv_report_contains_only_successful_instances() {
    let temp = tempdir().unwrap();
    let input_ok = temp.path().join("ok");
    let input_bad = temp.path().join("bad");
    let output = temp.path().join("output");
    fs::create_dir_all(&input_ok).unwrap();
    fs::create_dir_all(&input_bad).unwrap();
    write_square_stl(&input_ok.join("ok.stl"));
    write_square_stl(&input_bad.join("too_big.stl"));

    let config = temp.path().join("prints.toml");
    fs::write(
        &config,
        format!(
            r#"
            [printers.mk4]
            bed = {{ x = 30, y = 30 }}

            [printers.tiny]
            bed = {{ x = 5, y = 5 }}

            [[sets]]
            name = "ok"
            printer = "mk4"
            source = {{ type = "directories", directories = ["{}"] }}

            [[sets]]
            name = "bad"
            printer = "tiny"
            source = {{ type = "directories", directories = ["{}"] }}
            "#,
            input_ok.display(),
            input_bad.display()
        ),
    )
    .unwrap();

    Command::cargo_bin("plater-rs")
        .unwrap()
        .arg(&config)
        .arg("--output-dir")
        .arg(&output)
        .arg("--keep-going")
        .args(["--placement-report", "report.csv"])
        .assert()
        .failure()
        .code(1);

    let mut reader = csv::Reader::from_path(output.join("report.csv")).unwrap();
    let rows = reader
        .records()
        .collect::<std::result::Result<Vec<_>, _>>()
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert!(rows[0].iter().any(|field| field == "ok"));
    assert!(!rows[0].iter().any(|field| field == "bad"));
}

#[test]
fn default_failure_stays_atomic_and_writes_nothing() {
    let temp = tempdir().unwrap();
    let input_ok = temp.path().join("ok");
    let input_bad = temp.path().join("bad");
    let output = temp.path().join("output");
    fs::create_dir_all(&input_ok).unwrap();
    fs::create_dir_all(&input_bad).unwrap();
    write_square_stl(&input_ok.join("ok.stl"));
    write_square_stl(&input_bad.join("too_big.stl"));

    let config = temp.path().join("prints.toml");
    fs::write(
        &config,
        format!(
            r#"
            [printers.mk4]
            bed = {{ x = 30, y = 30 }}

            [printers.tiny]
            bed = {{ x = 5, y = 5 }}

            [[sets]]
            name = "ok"
            printer = "mk4"
            source = {{ type = "directories", directories = ["{}"] }}

            [[sets]]
            name = "bad"
            printer = "tiny"
            source = {{ type = "directories", directories = ["{}"] }}
            "#,
            input_ok.display(),
            input_bad.display()
        ),
    )
    .unwrap();

    Command::cargo_bin("plater-rs")
        .unwrap()
        .arg(&config)
        .arg("--output-dir")
        .arg(&output)
        .arg("--placement-report")
        .assert()
        .failure()
        .code(1);

    assert!(!output.join("mk4/ok.3mf").exists());
    assert!(!output.join("report.json").exists());
}

#[test]
fn full_run_reports_multi_island_warning() {
    let temp = tempdir().unwrap();
    let input = temp.path().join("input");
    let output = temp.path().join("output");
    fs::create_dir_all(&input).unwrap();
    fs::write(
        input.join("multi.stl"),
        "solid multi\n\
         facet normal 0 0 1\n outer loop\n vertex 0 0 0\n vertex 5 0 0\n vertex 5 5 0\n endloop\n endfacet\n\
         facet normal 0 0 1\n outer loop\n vertex 0 0 0\n vertex 5 5 0\n vertex 0 5 0\n endloop\n endfacet\n\
         facet normal 0 0 1\n outer loop\n vertex 10 0 0\n vertex 15 0 0\n vertex 15 5 0\n endloop\n endfacet\n\
         facet normal 0 0 1\n outer loop\n vertex 10 0 0\n vertex 15 5 0\n vertex 10 5 0\n endloop\n endfacet\n\
         endsolid multi\n",
    )
    .unwrap();

    let config = temp.path().join("prints.toml");
    fs::write(
        &config,
        format!(
            r#"
            [printers.mk4]
            bed = {{ x = 25, y = 15 }}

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
        .arg("--output-dir")
        .arg(&output)
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "Warning: multi has a disconnected multi-island footprint",
        ));
}

#[test]
fn full_run_rejects_output_collision() {
    let temp = tempdir().unwrap();
    let input = temp.path().join("input");
    let output = temp.path().join("output");
    fs::create_dir_all(&input).unwrap();
    fs::create_dir_all(output.join("mk4")).unwrap();
    fs::write(output.join("mk4/brackets.3mf"), b"exists").unwrap();
    fs::write(
        input.join("square.stl"),
        "solid square\n\
         facet normal 0 0 1\n outer loop\n vertex 0 0 0\n vertex 10 0 0\n vertex 10 10 0\n endloop\n endfacet\n\
         facet normal 0 0 1\n outer loop\n vertex 0 0 0\n vertex 10 10 0\n vertex 0 10 0\n endloop\n endfacet\n\
         endsolid square\n",
    )
    .unwrap();

    let config = temp.path().join("prints.toml");
    fs::write(
        &config,
        format!(
            r#"
            [printers.mk4]
            bed = {{ x = 25, y = 15 }}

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
        .arg("--output-dir")
        .arg(&output)
        .assert()
        .failure()
        .stderr(predicate::str::contains("failed to write"))
        .stderr(predicate::str::contains("output path already exists"));
}

#[test]
fn overwrite_replaces_expected_multibed_output_file() {
    let temp = tempdir().unwrap();
    let input = temp.path().join("input");
    let output = temp.path().join("output");
    fs::create_dir_all(&input).unwrap();
    fs::create_dir_all(output.join("mk4")).unwrap();
    write_square_stl(&input.join("square.stl"));
    fs::write(output.join("mk4/brackets.3mf"), b"old").unwrap();

    let config = temp.path().join("prints.toml");
    fs::write(
        &config,
        format!(
            r#"
            [printers.mk4]
            bed = {{ x = 25, y = 15 }}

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
        .arg("--output-dir")
        .arg(&output)
        .arg("--overwrite")
        .assert()
        .success();

    assert!(output.join("mk4/brackets.3mf").metadata().unwrap().len() > 3);
}

#[test]
fn clean_output_removes_both_layout_shapes_for_selected_set_only() {
    let temp = tempdir().unwrap();
    let input = temp.path().join("input");
    let output = temp.path().join("output");
    fs::create_dir_all(&input).unwrap();
    fs::create_dir_all(output.join("mk4/brackets")).unwrap();
    fs::create_dir_all(output.join("mk4/other")).unwrap();
    write_square_stl(&input.join("square.stl"));
    fs::write(output.join("mk4/brackets.3mf"), b"old multi").unwrap();
    fs::write(output.join("mk4/brackets/plate_001.3mf"), b"old plate").unwrap();
    fs::write(output.join("mk4/brackets/notes.txt"), b"keep").unwrap();
    fs::write(output.join("mk4/other.3mf"), b"keep").unwrap();
    fs::write(output.join("mk4/other/plate_001.3mf"), b"keep").unwrap();

    let config = temp.path().join("prints.toml");
    fs::write(
        &config,
        format!(
            r#"
            [defaults]
            layout = "per-plate"

            [printers.mk4]
            bed = {{ x = 25, y = 15 }}

            [[sets]]
            name = "brackets"
            printer = "mk4"
            source = {{ type = "directories", directories = ["{}"] }}

            [[sets]]
            name = "other"
            printer = "mk4"
            source = {{ type = "directories", directories = ["{}"] }}
            "#,
            input.display(),
            input.display()
        ),
    )
    .unwrap();

    Command::cargo_bin("plater-rs")
        .unwrap()
        .arg(&config)
        .arg("--output-dir")
        .arg(&output)
        .arg("--set")
        .arg("brackets")
        .arg("--clean-output")
        .assert()
        .success();

    assert!(!output.join("mk4/brackets.3mf").exists());
    assert!(output.join("mk4/brackets/plate_001.3mf").exists());
    assert!(output.join("mk4/brackets/notes.txt").exists());
    assert!(output.join("mk4/other.3mf").exists());
    assert!(output.join("mk4/other/plate_001.3mf").exists());
}

#[test]
fn clean_output_does_not_run_on_dry_run() {
    let temp = tempdir().unwrap();
    let input = temp.path().join("input");
    let output = temp.path().join("output");
    fs::create_dir_all(&input).unwrap();
    fs::create_dir_all(output.join("mk4")).unwrap();
    write_square_stl(&input.join("square.stl"));
    fs::write(output.join("mk4/brackets.3mf"), b"old").unwrap();

    let config = temp.path().join("prints.toml");
    fs::write(
        &config,
        format!(
            r#"
            [printers.mk4]
            bed = {{ x = 25, y = 15 }}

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
        .arg("--output-dir")
        .arg(&output)
        .arg("--dry-run")
        .arg("--clean-output")
        .assert()
        .success();

    assert_eq!(fs::read(output.join("mk4/brackets.3mf")).unwrap(), b"old");
}

#[test]
fn path_traversing_names_are_rejected_at_config_load() {
    let temp = tempdir().unwrap();
    let input = temp.path().join("input");
    let output = temp.path().join("output");
    let outside = temp.path().join("outside");
    fs::create_dir_all(&input).unwrap();
    fs::create_dir_all(&output).unwrap();
    fs::create_dir_all(&outside).unwrap();
    write_square_stl(&input.join("square.stl"));
    fs::write(outside.join("plate_001.3mf"), b"outside").unwrap();

    let config = temp.path().join("prints.toml");
    fs::write(
        &config,
        format!(
            r#"
            [printers.".."]
            bed = {{ x = 25, y = 15 }}

            [[sets]]
            name = "outside"
            printer = ".."
            source = {{ type = "directories", directories = ["{}"] }}
            "#,
            input.display()
        ),
    )
    .unwrap();

    Command::cargo_bin("plater-rs")
        .unwrap()
        .arg(&config)
        .arg("--output-dir")
        .arg(&output)
        .arg("--clean-output")
        .assert()
        .failure()
        .stderr(predicate::str::contains("not safe for output paths"));

    assert_eq!(fs::read(outside.join("plate_001.3mf")).unwrap(), b"outside");
}

#[test]
fn overwrite_does_not_remove_stale_extra_files_or_directories() {
    let temp = tempdir().unwrap();
    let input = temp.path().join("input");
    let output = temp.path().join("output");
    fs::create_dir_all(&input).unwrap();
    fs::create_dir_all(output.join("mk4/brackets")).unwrap();
    write_square_stl(&input.join("square.stl"));
    fs::write(output.join("mk4/brackets/plate_001.3mf"), b"old").unwrap();
    fs::write(output.join("mk4/brackets/plate_999.3mf"), b"stale").unwrap();

    let config = temp.path().join("prints.toml");
    fs::write(
        &config,
        format!(
            r#"
            [printers.mk4]
            bed = {{ x = 25, y = 15 }}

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
        .arg("--output-dir")
        .arg(&output)
        .arg("--layout")
        .arg("per-plate")
        .arg("--overwrite")
        .assert()
        .success();

    assert!(
        output
            .join("mk4/brackets/plate_001.3mf")
            .metadata()
            .unwrap()
            .len()
            > 3
    );
    assert_eq!(
        fs::read(output.join("mk4/brackets/plate_999.3mf")).unwrap(),
        b"stale"
    );
}

#[test]
fn overwrite_fails_when_expected_output_is_a_directory() {
    let temp = tempdir().unwrap();
    let input = temp.path().join("input");
    let output = temp.path().join("output");
    fs::create_dir_all(&input).unwrap();
    fs::create_dir_all(output.join("mk4/brackets.3mf")).unwrap();
    write_square_stl(&input.join("square.stl"));

    let config = temp.path().join("prints.toml");
    fs::write(
        &config,
        format!(
            r#"
            [printers.mk4]
            bed = {{ x = 25, y = 15 }}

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
        .arg("--output-dir")
        .arg(&output)
        .arg("--overwrite")
        .assert()
        .failure()
        .stderr(predicate::str::contains(
            "output path exists as a directory",
        ));

    assert!(output.join("mk4/brackets.3mf").is_dir());
}

#[test]
fn clean_output_refuses_project_config_directory_as_output_dir() {
    let temp = tempdir().unwrap();
    let input = temp.path().join("input");
    fs::create_dir_all(&input).unwrap();
    write_square_stl(&input.join("square.stl"));

    let config = temp.path().join("prints.toml");
    fs::write(
        &config,
        format!(
            r#"
            [printers.mk4]
            bed = {{ x = 25, y = 15 }}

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
        .arg("--output-dir")
        .arg(temp.path())
        .arg("--clean-output")
        .assert()
        .failure()
        .stderr(predicate::str::contains("project config directory"));
}

#[test]
fn clean_output_runs_only_after_packing_succeeds() {
    let temp = tempdir().unwrap();
    let input = temp.path().join("input");
    let output = temp.path().join("output");
    fs::create_dir_all(&input).unwrap();
    fs::create_dir_all(output.join("mk4")).unwrap();
    write_square_stl(&input.join("too_big.stl"));
    fs::write(output.join("mk4/brackets.3mf"), b"old").unwrap();

    let config = temp.path().join("prints.toml");
    fs::write(
        &config,
        format!(
            r#"
            [printers.mk4]
            bed = {{ x = 5, y = 5 }}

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
        .arg("--output-dir")
        .arg(&output)
        .arg("--clean-output")
        .assert()
        .failure();

    assert_eq!(fs::read(output.join("mk4/brackets.3mf")).unwrap(), b"old");
}

#[test]
fn explicit_per_plate_layout_preserves_v0_1_layout() {
    let temp = tempdir().unwrap();
    let input = temp.path().join("input");
    let output = temp.path().join("output");
    fs::create_dir_all(&input).unwrap();
    fs::write(
        input.join("square.stl"),
        "solid square\n\
         facet normal 0 0 1\n outer loop\n vertex 0 0 0\n vertex 10 0 0\n vertex 10 10 0\n endloop\n endfacet\n\
         facet normal 0 0 1\n outer loop\n vertex 0 0 0\n vertex 10 10 0\n vertex 0 10 0\n endloop\n endfacet\n\
         endsolid square\n",
    )
    .unwrap();

    let config = temp.path().join("prints.toml");
    fs::write(
        &config,
        format!(
            r#"
            [printers.mk4]
            bed = {{ x = 25, y = 15 }}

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
        .arg("--output-dir")
        .arg(&output)
        .arg("--layout")
        .arg("per-plate")
        .assert()
        .success()
        .stdout(predicate::str::contains("Wrote 1 plate"));

    assert!(output.join("mk4/brackets/plate_001.3mf").exists());
}

#[test]
fn explicit_prusaslicer_multi_layout_writes_one_project_file_per_set() {
    let temp = tempdir().unwrap();
    let input = temp.path().join("input");
    let output = temp.path().join("output");
    fs::create_dir_all(&input).unwrap();
    fs::write(
        input.join("square.stl"),
        "solid square\n\
         facet normal 0 0 1\n outer loop\n vertex 0 0 0\n vertex 10 0 0\n vertex 10 10 0\n endloop\n endfacet\n\
         facet normal 0 0 1\n outer loop\n vertex 0 0 0\n vertex 10 10 0\n vertex 0 10 0\n endloop\n endfacet\n\
         endsolid square\n",
    )
    .unwrap();

    let config = temp.path().join("prints.toml");
    fs::write(
        &config,
        format!(
            r#"
            [printers.mk4]
            bed = {{ x = 25, y = 15 }}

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
        .arg("--output-dir")
        .arg(&output)
        .arg("--slicer")
        .arg("prusaslicer")
        .arg("--layout")
        .arg("multi")
        .assert()
        .success()
        .stdout(predicate::str::contains("Wrote 1 plate"));

    assert!(output.join("mk4/brackets.3mf").exists());
    assert!(!output.join("mk4/brackets/plate_001.3mf").exists());
}

#[test]
fn orcaslicer_multi_layout_writes_one_project_file_per_set() {
    let temp = tempdir().unwrap();
    let source_dir = temp.path().join("parts");
    let output_dir = temp.path().join("output");
    fs::create_dir(&source_dir).unwrap();
    write_square_stl(&source_dir.join("gear.stl"));
    let project = temp.path().join("prints.toml");
    fs::write(
        &project,
        r#"
        [defaults]
        slicer = "orcaslicer"
        layout = "multi"

        [printers.mini]
        bed = { x = 100, y = 100 }

        [[sets]]
        name = "gears"
        printer = "mini"
        source = { type = "directories", directories = ["parts"] }
        "#,
    )
    .unwrap();

    Command::cargo_bin("plater-rs")
        .unwrap()
        .arg(&project)
        .arg("--no-global-config")
        .arg("--output-dir")
        .arg(&output_dir)
        .assert()
        .success();

    let output = output_dir.join("mini/gears.3mf");
    assert!(output.exists(), "expected Orca multi output at {output:?}");
    let file = std::fs::File::open(output).unwrap();
    let mut archive = zip::ZipArchive::new(file).unwrap();
    assert!(archive.by_name("Metadata/model_settings.config").is_ok());
}

#[test]
fn full_run_applies_set_defaults_and_filename_transform_overrides() {
    let temp = tempdir().unwrap();
    let input = temp.path().join("input");
    let output = temp.path().join("output");
    fs::create_dir_all(&input).unwrap();
    fs::write(
        input.join("rect_r90_s50.stl"),
        "solid rect\n\
         facet normal 0 0 1\n outer loop\n vertex 0 0 5\n vertex 20 0 5\n vertex 20 10 5\n endloop\n endfacet\n\
         facet normal 0 0 1\n outer loop\n vertex 0 0 5\n vertex 20 10 5\n vertex 0 10 5\n endloop\n endfacet\n\
         endsolid rect\n",
    )
    .unwrap();

    let config = temp.path().join("prints.toml");
    fs::write(
        &config,
        format!(
            r#"
            [defaults]
            output_dir = "{}"

            [printers.mk4]
            bed = {{ x = 25, y = 25 }}

            [[sets]]
            name = "brackets"
            printer = "mk4"
            model_rotation_degrees = 180
            scale_percent = 200
            source = {{ type = "directories", directories = ["{}"] }}
            "#,
            output.display(),
            input.display()
        ),
    )
    .unwrap();

    Command::cargo_bin("plater-rs")
        .unwrap()
        .arg(&config)
        .assert()
        .success()
        .stdout(predicate::str::contains("Wrote 1 plate"));

    let model = read_zip_entry(&output.join("mk4/brackets.3mf"), "3D/3dmodel.model");
    assert!(model.contains("name=\"rect\""));
    let vertices = model_vertices(&model);
    assert_contains_vertex(&vertices, (0.0, 0.0, 0.0));
    assert_contains_vertex(&vertices, (0.0, 10.0, 0.0));
    assert_contains_vertex(&vertices, (-5.0, 10.0, 0.0));
}
