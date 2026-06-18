use std::{
    fs,
    path::{Component, Path},
};

use anyhow::{Context, Result, bail};
use camino::{Utf8Path, Utf8PathBuf};
use clap::ValueEnum;
use plater_core::{BedSize, KeepOutZone, PackWarning, PackablePart, PartSource, Plate, UsableRect};
use serde::Serialize;

use crate::config::{Layout, Slicer};
use crate::report::pack_warning_text;

/// Placement report serialization format.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum PlacementReportFormat {
    /// Nested JSON report.
    #[value(name = "json")]
    Json,
    /// Flat one-row-per-instance CSV report.
    #[value(name = "csv")]
    Csv,
}

impl PlacementReportFormat {
    /// Default filename used when `--placement-report` has no value.
    pub fn default_filename(self) -> &'static str {
        match self {
            Self::Json => "report.json",
            Self::Csv => "report.csv",
        }
    }
}

/// Resolved report output request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlacementReportRequest {
    /// Report path under the output directory.
    pub path: Utf8PathBuf,
    /// Requested report format.
    pub format: PlacementReportFormat,
}

/// Resolves optional report CLI args into a concrete report request.
pub fn resolve_report_request(
    output_dir: &Utf8Path,
    placement_report: Option<Option<String>>,
) -> Result<Option<PlacementReportRequest>> {
    let Some(filename) = placement_report else {
        return Ok(None);
    };

    let filename =
        filename.unwrap_or_else(|| PlacementReportFormat::Json.default_filename().to_owned());
    validate_plain_report_filename(&filename)?;
    let format = infer_report_format(&filename)?;

    Ok(Some(PlacementReportRequest {
        path: output_dir.join(filename),
        format,
    }))
}

fn infer_report_format(filename: &str) -> Result<PlacementReportFormat> {
    let lower = filename.to_ascii_lowercase();
    if lower.ends_with(".json") {
        Ok(PlacementReportFormat::Json)
    } else if lower.ends_with(".csv") {
        Ok(PlacementReportFormat::Csv)
    } else {
        bail!("placement report filename must end in .json or .csv: {filename}");
    }
}

/// Source kind written to placement reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceKind {
    /// Directory discovery source.
    Directories,
    /// Explicit manifest source.
    Manifest,
}

impl SourceKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Directories => "directories",
            Self::Manifest => "manifest",
        }
    }
}

/// Context for writing one placement report.
#[derive(Debug)]
pub struct PlacementReportContext<'a> {
    /// plater-rs binary version.
    pub tool_version: &'a str,
    /// RFC 3339 timestamp with offset.
    pub generated_at: String,
    /// Requested set worker count.
    pub thread_count: usize,
    /// Slicer compatibility target.
    pub slicer: Slicer,
    /// Output layout.
    pub layout: Layout,
    /// Resolved output directory.
    pub output_dir: &'a Utf8Path,
    /// Selected set names in config order.
    pub selected_sets: Vec<String>,
    /// Packed sets in config order.
    pub sets: Vec<PlacementReportSet<'a>>,
}

/// One set included in a placement report.
#[derive(Debug)]
pub enum PlacementReportSet<'a> {
    /// Successfully packed set with placement details.
    Success(PlacementReportSuccessSet<'a>),
    /// Failed set included in JSON reports.
    Failed(PlacementReportFailedSet),
}

/// One successfully packed set included in a placement report.
#[derive(Debug)]
pub struct PlacementReportSuccessSet<'a> {
    /// Zero-based config-order index.
    pub index: usize,
    /// Set name.
    pub name: &'a str,
    /// Printer name.
    pub printer: &'a str,
    /// Full bed size.
    pub bed: BedSize,
    /// Margin-inset usable bed rectangle.
    pub usable_rect: UsableRect,
    /// Rectangular unavailable bed areas in config order.
    pub keep_out_zones: Vec<KeepOutZone>,
    /// Requested spacing in millimeters.
    pub spacing: f64,
    /// Source kind.
    pub source_kind: SourceKind,
    /// Set pack elapsed seconds.
    pub elapsed_seconds: f64,
    /// Pack warnings.
    pub warnings: Vec<PackWarning>,
    /// Unique loaded parts.
    pub parts: &'a [PackablePart],
    /// Packed plates.
    pub plates: &'a [Plate],
    /// Output path per plate in `plates` order.
    pub plate_output_paths: Vec<Utf8PathBuf>,
}

/// One failed set included in JSON placement reports.
#[derive(Debug, Clone)]
pub struct PlacementReportFailedSet {
    /// Zero-based config-order index.
    pub index: usize,
    /// Set name.
    pub name: String,
    /// Printer name.
    pub printer: String,
    /// Source kind.
    pub source_kind: SourceKind,
    /// Exit-code category.
    pub error_kind: String,
    /// Rendered error chain.
    pub error_message: String,
}

/// Writes a placement report in the requested format.
pub fn write_placement_report(
    path: &Utf8Path,
    format: PlacementReportFormat,
    context: &PlacementReportContext<'_>,
) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("failed to create report directory: {parent}"))?;
    }

    match format {
        PlacementReportFormat::Json => write_json_report(path, context),
        PlacementReportFormat::Csv => write_csv_report(path, context),
    }
}

/// Checks report path collisions before expensive work starts.
pub fn preflight_report_output(
    request: Option<&PlacementReportRequest>,
    output_dir: &Utf8Path,
    overwrite: bool,
) -> Result<()> {
    let Some(request) = request else {
        return Ok(());
    };

    if !request.path.exists() {
        return Ok(());
    }

    if request.path.is_dir() {
        bail!(
            "placement report path exists as a directory: {}",
            request.path
        );
    }

    if !overwrite {
        bail!("placement report path already exists: {}", request.path);
    }

    verify_report_target_under_output_dir(output_dir, &request.path)?;

    Ok(())
}

fn verify_report_target_under_output_dir(output_dir: &Utf8Path, path: &Utf8Path) -> Result<()> {
    let root = std::fs::canonicalize(output_dir)
        .with_context(|| format!("failed to canonicalize output directory: {output_dir}"))?;
    let target = std::fs::canonicalize(path)
        .with_context(|| format!("failed to canonicalize placement report path: {path}"))?;
    if target == root || !target.starts_with(&root) {
        bail!("placement report path is outside output directory: {path}");
    }
    Ok(())
}

fn write_json_report(path: &Utf8Path, context: &PlacementReportContext<'_>) -> Result<()> {
    let report = JsonReport {
        run: JsonRun {
            tool_version: context.tool_version,
            generated_at: &context.generated_at,
            thread_count: context.thread_count,
            slicer: slicer_name(context.slicer),
            layout: layout_name(context.layout),
            output_dir: context.output_dir.as_str(),
            selected_sets: &context.selected_sets,
        },
        sets: context.sets.iter().map(json_set).collect(),
    };

    let file = fs::File::create(path)
        .with_context(|| format!("failed to create placement report: {path}"))?;
    serde_json::to_writer_pretty(file, &report)
        .with_context(|| format!("failed to write placement report: {path}"))
}

fn write_csv_report(path: &Utf8Path, context: &PlacementReportContext<'_>) -> Result<()> {
    let mut writer = csv::Writer::from_path(path)
        .with_context(|| format!("failed to create placement report: {path}"))?;

    for set in &context.sets {
        let PlacementReportSet::Success(set) = set else {
            continue;
        };
        let warnings = rendered_warnings(&set.warnings).join("; ");
        let keep_out_zones = format_keep_out_zones(&set.keep_out_zones);
        for plate_rows in instance_rows(set) {
            for row in plate_rows.instances {
                writer.serialize(CsvRow {
                    tool_version: context.tool_version,
                    generated_at: &context.generated_at,
                    thread_count: context.thread_count,
                    slicer: slicer_name(context.slicer),
                    layout: layout_name(context.layout),
                    output_dir: context.output_dir.as_str(),
                    set_index: set.index,
                    set_name: set.name,
                    source_kind: set.source_kind.as_str(),
                    printer: set.printer,
                    bed_x_mm: set.bed.x,
                    bed_y_mm: set.bed.y,
                    usable_left_mm: set.usable_rect.left,
                    usable_bottom_mm: set.usable_rect.bottom,
                    usable_right_mm: set.usable_rect.right,
                    usable_top_mm: set.usable_rect.top,
                    keep_out_zones: &keep_out_zones,
                    spacing_mm: set.spacing,
                    set_elapsed_seconds: set.elapsed_seconds,
                    set_warnings: &warnings,
                    plate_index: plate_rows.plate_index,
                    plate_output_path: plate_rows.output_path.as_str(),
                    plate_instance_count: plate_rows.plate_instance_count,
                    part_display_name: &row.display_name,
                    source_path: &row.source_path,
                    instance_number: row.instance_number,
                    quantity_index: row.quantity_index,
                    x_mm: row.x_mm,
                    y_mm: row.y_mm,
                    rotation_degrees: row.rotation_degrees,
                })?;
            }
        }
    }

    writer.flush()?;
    Ok(())
}

#[derive(Serialize)]
struct JsonReport<'a> {
    run: JsonRun<'a>,
    sets: Vec<JsonSet>,
}

#[derive(Serialize)]
struct JsonRun<'a> {
    tool_version: &'a str,
    generated_at: &'a str,
    thread_count: usize,
    slicer: &'a str,
    layout: &'a str,
    output_dir: &'a str,
    selected_sets: &'a [String],
}

#[derive(Serialize)]
#[serde(untagged)]
enum JsonSet {
    Success(JsonSuccessSet),
    Failed(JsonFailedSet),
}

#[derive(Serialize)]
struct JsonSuccessSet {
    index: usize,
    name: String,
    printer: String,
    status: &'static str,
    bed: JsonBed,
    usable_rect: JsonUsableRect,
    keep_out_zones: Vec<JsonKeepOutZone>,
    spacing: f64,
    source_kind: &'static str,
    elapsed_seconds: f64,
    warnings: Vec<String>,
    plates: Vec<JsonPlate>,
}

#[derive(Serialize)]
struct JsonFailedSet {
    index: usize,
    name: String,
    printer: String,
    source_kind: &'static str,
    status: &'static str,
    error: JsonSetError,
}

#[derive(Serialize)]
struct JsonSetError {
    kind: String,
    message: String,
}

#[derive(Serialize)]
struct JsonBed {
    x_mm: f64,
    y_mm: f64,
}

#[derive(Serialize)]
struct JsonUsableRect {
    left_mm: f64,
    bottom_mm: f64,
    right_mm: f64,
    top_mm: f64,
}

#[derive(Serialize)]
struct JsonKeepOutZone {
    left_mm: f64,
    bottom_mm: f64,
    right_mm: f64,
    top_mm: f64,
}

#[derive(Serialize)]
struct JsonPlate {
    index: usize,
    output_path: String,
    instance_count: usize,
    instances: Vec<JsonInstance>,
}

#[derive(Serialize)]
struct JsonInstance {
    display_name: String,
    source_path: String,
    instance_number: usize,
    quantity_index: usize,
    x_mm: f64,
    y_mm: f64,
    rotation_degrees: u16,
}

#[derive(Serialize)]
struct CsvRow<'a> {
    tool_version: &'a str,
    generated_at: &'a str,
    thread_count: usize,
    slicer: &'a str,
    layout: &'a str,
    output_dir: &'a str,
    set_index: usize,
    set_name: &'a str,
    source_kind: &'a str,
    printer: &'a str,
    bed_x_mm: f64,
    bed_y_mm: f64,
    usable_left_mm: f64,
    usable_bottom_mm: f64,
    usable_right_mm: f64,
    usable_top_mm: f64,
    keep_out_zones: &'a str,
    spacing_mm: f64,
    set_elapsed_seconds: f64,
    set_warnings: &'a str,
    plate_index: usize,
    plate_output_path: &'a str,
    plate_instance_count: usize,
    part_display_name: &'a str,
    source_path: &'a str,
    instance_number: usize,
    quantity_index: usize,
    x_mm: f64,
    y_mm: f64,
    rotation_degrees: u16,
}

struct PlateRows {
    plate_index: usize,
    output_path: Utf8PathBuf,
    plate_instance_count: usize,
    instances: Vec<InstanceRow>,
}

struct InstanceRow {
    display_name: String,
    source_path: String,
    instance_number: usize,
    quantity_index: usize,
    x_mm: f64,
    y_mm: f64,
    rotation_degrees: u16,
}

fn json_set(set: &PlacementReportSet<'_>) -> JsonSet {
    match set {
        PlacementReportSet::Success(set) => JsonSet::Success(JsonSuccessSet {
            index: set.index,
            name: set.name.to_owned(),
            printer: set.printer.to_owned(),
            status: "success",
            bed: JsonBed {
                x_mm: set.bed.x,
                y_mm: set.bed.y,
            },
            usable_rect: JsonUsableRect {
                left_mm: set.usable_rect.left,
                bottom_mm: set.usable_rect.bottom,
                right_mm: set.usable_rect.right,
                top_mm: set.usable_rect.top,
            },
            keep_out_zones: set
                .keep_out_zones
                .iter()
                .map(|zone| JsonKeepOutZone {
                    left_mm: zone.left,
                    bottom_mm: zone.bottom,
                    right_mm: zone.right,
                    top_mm: zone.top,
                })
                .collect(),
            spacing: set.spacing,
            source_kind: set.source_kind.as_str(),
            elapsed_seconds: set.elapsed_seconds,
            warnings: rendered_warnings(&set.warnings),
            plates: instance_rows(set)
                .into_iter()
                .map(|plate| JsonPlate {
                    index: plate.plate_index,
                    output_path: plate.output_path.to_string(),
                    instance_count: plate.plate_instance_count,
                    instances: plate
                        .instances
                        .into_iter()
                        .map(|instance| JsonInstance {
                            display_name: instance.display_name,
                            source_path: instance.source_path,
                            instance_number: instance.instance_number,
                            quantity_index: instance.quantity_index,
                            x_mm: instance.x_mm,
                            y_mm: instance.y_mm,
                            rotation_degrees: instance.rotation_degrees,
                        })
                        .collect(),
                })
                .collect(),
        }),
        PlacementReportSet::Failed(set) => JsonSet::Failed(JsonFailedSet {
            index: set.index,
            name: set.name.clone(),
            printer: set.printer.clone(),
            source_kind: set.source_kind.as_str(),
            status: "failed",
            error: JsonSetError {
                kind: set.error_kind.clone(),
                message: set.error_message.clone(),
            },
        }),
    }
}

fn instance_rows(set: &PlacementReportSuccessSet<'_>) -> Vec<PlateRows> {
    let mut next_instance_number = 1;
    let mut per_part_counts = vec![0usize; set.parts.len()];

    set.plates
        .iter()
        .enumerate()
        .map(|(plate_offset, plate)| {
            let instances = plate
                .placements
                .iter()
                .map(|placement| {
                    per_part_counts[placement.part_index] += 1;
                    let part = &set.parts[placement.part_index];
                    let row = InstanceRow {
                        display_name: part.display_name.clone(),
                        source_path: part_source_path(part),
                        instance_number: next_instance_number,
                        quantity_index: per_part_counts[placement.part_index],
                        x_mm: placement.x,
                        y_mm: placement.y,
                        rotation_degrees: placement.rotation_degrees,
                    };
                    next_instance_number += 1;
                    row
                })
                .collect::<Vec<_>>();

            PlateRows {
                plate_index: plate.index,
                output_path: set.plate_output_paths[plate_offset].clone(),
                plate_instance_count: plate.placements.len(),
                instances,
            }
        })
        .collect()
}

fn rendered_warnings(warnings: &[PackWarning]) -> Vec<String> {
    warnings.iter().map(pack_warning_text).collect()
}

fn format_keep_out_zones(zones: &[KeepOutZone]) -> String {
    zones
        .iter()
        .map(|zone| {
            format!(
                "{},{},{},{}",
                format_report_number(zone.left),
                format_report_number(zone.bottom),
                format_report_number(zone.right),
                format_report_number(zone.top)
            )
        })
        .collect::<Vec<_>>()
        .join(";")
}

fn format_report_number(value: f64) -> String {
    if value.fract() == 0.0 {
        format!("{value:.0}")
    } else {
        value.to_string()
    }
}

fn part_source_path(part: &PackablePart) -> String {
    match &part.source {
        PartSource::Path(path) => path.to_string(),
    }
}

fn slicer_name(slicer: Slicer) -> &'static str {
    match slicer {
        Slicer::PrusaSlicer => "prusaslicer",
        Slicer::OrcaSlicer => "orcaslicer",
    }
}

fn layout_name(layout: Layout) -> &'static str {
    match layout {
        Layout::PerPlate => "per-plate",
        Layout::Multi => "multi",
    }
}

fn validate_plain_report_filename(filename: &str) -> Result<()> {
    if filename.is_empty() || filename.contains('/') || filename.contains('\\') {
        bail!("placement report filename must be a plain filename: {filename}");
    }

    let mut components = Path::new(filename).components();
    match (components.next(), components.next()) {
        (Some(Component::Normal(_)), None) => Ok(()),
        _ => bail!("placement report filename must be a plain filename: {filename}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn report_request_uses_default_json_filename() {
        let output = Utf8Path::new("output");

        let request = resolve_report_request(output, Some(None)).unwrap().unwrap();

        assert_eq!(request.path, Utf8PathBuf::from("output/report.json"));
        assert_eq!(request.format, PlacementReportFormat::Json);
    }

    #[test]
    fn explicit_report_filename_is_literal_and_format_is_inferred() {
        let output = Utf8Path::new("output");

        let request = resolve_report_request(output, Some(Some("custom.CSV".to_owned())))
            .unwrap()
            .unwrap();

        assert_eq!(request.path, Utf8PathBuf::from("output/custom.CSV"));
        assert_eq!(request.format, PlacementReportFormat::Csv);
    }

    #[test]
    fn explicit_report_filename_requires_known_extension() {
        let error =
            resolve_report_request(Utf8Path::new("output"), Some(Some("custom.txt".to_owned())))
                .unwrap_err();

        assert!(error.to_string().contains("must end in .json or .csv"));
    }

    #[test]
    fn path_like_report_filenames_are_rejected() {
        for filename in ["", ".", "..", "../x.json", "nested/x.json", "x.json/"] {
            let error =
                resolve_report_request(Utf8Path::new("output"), Some(Some(filename.to_owned())))
                    .unwrap_err();

            assert!(
                error.to_string().contains("plain filename"),
                "expected plain filename error for {filename:?}; got {error:#}"
            );
        }
    }
}

#[cfg(test)]
mod writer_tests {
    use super::*;

    use plater_core::{
        BedShape, BedSize, KeepOutZone, PackRequest, PackResult, PackWarning, PartSource,
        PlacementRotationStep, PrinterProfile, ResolvedPart, UsableRect,
    };
    use tempfile::tempdir;

    fn write_square_stl(path: &Utf8Path) {
        std::fs::write(
            path,
            "solid square\n\
             facet normal 0 0 1\n outer loop\n vertex 0 0 0\n vertex 10 0 0\n vertex 10 10 0\n endloop\n endfacet\n\
             facet normal 0 0 1\n outer loop\n vertex 0 0 0\n vertex 10 10 0\n vertex 0 10 0\n endloop\n endfacet\n\
             endsolid square\n",
        )
        .unwrap();
    }

    fn fixture_pack_result(root: &Utf8Path, quantity: usize) -> PackResult {
        let source = root.join("gear.stl");
        write_square_stl(&source);

        plater_core::pack(PackRequest {
            set_name: "brackets".to_owned(),
            printer: PrinterProfile {
                name: "mk4".to_owned(),
                bed: BedSize { x: 50.0, y: 50.0 },
                bed_shape: BedShape::Rectangle,
                constraints: Default::default(),
            },
            spacing: 2.0,
            rotation_step: PlacementRotationStep::Ninety,
            parts: vec![ResolvedPart {
                display_name: "gear".to_owned(),
                source: PartSource::Path(source),
                quantity,
                transform: plater_core::ModelTransform::default(),
            }],
        })
        .unwrap()
    }

    fn fixture_report_set<'a>(result: &'a PackResult) -> PlacementReportSuccessSet<'a> {
        PlacementReportSuccessSet {
            index: 0,
            name: "brackets",
            printer: "mk4",
            bed: BedSize { x: 250.0, y: 210.0 },
            usable_rect: UsableRect {
                left: 0.0,
                bottom: 0.0,
                right: 250.0,
                top: 210.0,
            },
            keep_out_zones: vec![],
            spacing: 2.0,
            source_kind: SourceKind::Directories,
            elapsed_seconds: 1.25,
            warnings: vec![PackWarning::MultiIslandFootprint {
                part: "gear".to_owned(),
            }],
            parts: &result.parts,
            plates: &result.plates,
            plate_output_paths: result
                .plates
                .iter()
                .map(|_| Utf8PathBuf::from("output/mk4/brackets.3mf"))
                .collect(),
        }
    }

    fn fixture_context<'a>(sets: Vec<PlacementReportSet<'a>>) -> PlacementReportContext<'a> {
        PlacementReportContext {
            tool_version: "0.test",
            generated_at: "2026-06-17T12:34:56-07:00".to_owned(),
            thread_count: 2,
            slicer: crate::config::Slicer::PrusaSlicer,
            layout: crate::config::Layout::Multi,
            output_dir: Utf8Path::new("output"),
            selected_sets: vec!["brackets".to_owned()],
            sets,
        }
    }

    #[test]
    fn json_report_contains_nested_sets_plates_and_instances() {
        let temp = tempdir().unwrap();
        let root = Utf8PathBuf::from_path_buf(temp.path().to_path_buf()).unwrap();
        let path = root.join("report.json");
        let result = fixture_pack_result(&root, 2);
        let set = fixture_report_set(&result);

        write_placement_report(
            &path,
            PlacementReportFormat::Json,
            &fixture_context(vec![PlacementReportSet::Success(set)]),
        )
        .unwrap();

        let value: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(value["run"]["tool_version"], "0.test");
        assert_eq!(value["run"]["selected_sets"][0], "brackets");
        assert_eq!(value["sets"][0]["status"], "success");
        assert_eq!(value["sets"][0]["bed"]["x_mm"], 250.0);
        assert_eq!(
            value["sets"][0]["warnings"][0],
            "gear has a disconnected multi-island footprint"
        );
        assert_eq!(
            value["sets"][0]["plates"][0]["instances"][0]["instance_number"],
            1
        );
        assert_eq!(
            value["sets"][0]["plates"][0]["instances"][1]["quantity_index"],
            2
        );
    }

    #[test]
    fn json_report_includes_usable_rect_and_keep_out_zones() {
        let temp = tempdir().unwrap();
        let root = Utf8PathBuf::from_path_buf(temp.path().to_path_buf()).unwrap();
        let path = root.join("report.json");
        let result = fixture_pack_result(&root, 1);
        let mut set = fixture_report_set(&result);
        set.usable_rect = UsableRect {
            left: 10.0,
            bottom: 5.0,
            right: 240.0,
            top: 200.0,
        };
        set.keep_out_zones = vec![KeepOutZone {
            left: 20.0,
            bottom: 30.0,
            right: 40.0,
            top: 50.0,
        }];

        write_placement_report(
            &path,
            PlacementReportFormat::Json,
            &fixture_context(vec![PlacementReportSet::Success(set)]),
        )
        .unwrap();

        let value: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(value["sets"][0]["status"], "success");
        assert_eq!(value["sets"][0]["usable_rect"]["left_mm"], 10.0);
        assert_eq!(value["sets"][0]["usable_rect"]["bottom_mm"], 5.0);
        assert_eq!(value["sets"][0]["usable_rect"]["right_mm"], 240.0);
        assert_eq!(value["sets"][0]["usable_rect"]["top_mm"], 200.0);
        assert_eq!(value["sets"][0]["keep_out_zones"][0]["left_mm"], 20.0);
    }

    #[test]
    fn csv_report_writes_one_row_per_instance_with_escaped_warnings() {
        let temp = tempdir().unwrap();
        let root = Utf8PathBuf::from_path_buf(temp.path().to_path_buf()).unwrap();
        let path = root.join("report.csv");
        let result = fixture_pack_result(&root, 1);
        let set = fixture_report_set(&result);

        write_placement_report(
            &path,
            PlacementReportFormat::Csv,
            &fixture_context(vec![PlacementReportSet::Success(set)]),
        )
        .unwrap();

        let text = std::fs::read_to_string(&path).unwrap();
        let mut rows = csv::Reader::from_reader(text.as_bytes());
        let headers = rows.headers().unwrap().clone();
        assert!(headers.iter().any(|header| header == "tool_version"));
        assert!(headers.iter().any(|header| header == "set_warnings"));
        let records = rows
            .records()
            .collect::<std::result::Result<Vec<_>, _>>()
            .unwrap();
        assert_eq!(records.len(), 1);
        let row = &records[0];
        let warning_index = headers
            .iter()
            .position(|header| header == "set_warnings")
            .unwrap();
        assert_eq!(
            &row[warning_index],
            "gear has a disconnected multi-island footprint"
        );
    }

    #[test]
    fn csv_report_includes_usable_rect_and_quoted_keep_out_zones() {
        let temp = tempdir().unwrap();
        let root = Utf8PathBuf::from_path_buf(temp.path().to_path_buf()).unwrap();
        let path = root.join("report.csv");
        let result = fixture_pack_result(&root, 1);
        let mut set = fixture_report_set(&result);
        set.usable_rect = UsableRect {
            left: 10.0,
            bottom: 5.0,
            right: 240.0,
            top: 200.0,
        };
        set.keep_out_zones = vec![
            KeepOutZone {
                left: 20.0,
                bottom: 30.0,
                right: 40.0,
                top: 50.0,
            },
            KeepOutZone {
                left: 60.0,
                bottom: 70.0,
                right: 80.0,
                top: 90.0,
            },
        ];

        write_placement_report(
            &path,
            PlacementReportFormat::Csv,
            &fixture_context(vec![PlacementReportSet::Success(set)]),
        )
        .unwrap();

        let text = std::fs::read_to_string(&path).unwrap();
        let mut rows = csv::Reader::from_reader(text.as_bytes());
        let headers = rows.headers().unwrap().clone();
        for header in [
            "usable_left_mm",
            "usable_bottom_mm",
            "usable_right_mm",
            "usable_top_mm",
            "keep_out_zones",
        ] {
            assert!(headers.iter().any(|actual| actual == header));
        }
        let records = rows
            .records()
            .collect::<std::result::Result<Vec<_>, _>>()
            .unwrap();
        let row = &records[0];
        let keep_out_index = headers
            .iter()
            .position(|header| header == "keep_out_zones")
            .unwrap();
        assert_eq!(&row[keep_out_index], "20,30,40,50;60,70,80,90");
    }
}

#[cfg(test)]
mod preflight_tests {
    use super::*;

    use tempfile::tempdir;

    #[test]
    fn overwrite_preflight_refuses_report_path_outside_output_dir() {
        let temp = tempdir().unwrap();
        let root = Utf8PathBuf::from_path_buf(temp.path().to_path_buf()).unwrap();
        let output = root.join("output");
        let outside = root.join("report.json");
        std::fs::create_dir_all(&output).unwrap();
        std::fs::write(&outside, b"outside").unwrap();

        let request = PlacementReportRequest {
            path: outside,
            format: PlacementReportFormat::Json,
        };

        let error = preflight_report_output(Some(&request), &output, true).unwrap_err();

        assert!(error.to_string().contains("outside output directory"));
    }
}
