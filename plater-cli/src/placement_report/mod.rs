mod csv;
mod json;
mod request;

use std::fs;

use anyhow::{Context, Result};
use camino::{Utf8Path, Utf8PathBuf};
use clap::ValueEnum;
use plater_core::{BedSize, KeepOutZone, PackWarning, PackablePart, PartSource, Plate, UsableRect};

use crate::config::{Layout, Slicer};
use crate::report::pack_warning_text;

pub use request::{preflight_report_output, resolve_report_request};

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
        PlacementReportFormat::Json => json::write_json_report(path, context),
        PlacementReportFormat::Csv => csv::write_csv_report(path, context),
    }
}

pub(super) struct PlateRows {
    plate_index: usize,
    output_path: Utf8PathBuf,
    plate_instance_count: usize,
    instances: Vec<InstanceRow>,
}

pub(super) struct InstanceRow {
    display_name: String,
    source_path: String,
    instance_number: usize,
    quantity_index: usize,
    x_mm: f64,
    y_mm: f64,
    rotation_degrees: u16,
}

pub(super) fn instance_rows(set: &PlacementReportSuccessSet<'_>) -> Vec<PlateRows> {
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

pub(super) fn rendered_warnings(warnings: &[PackWarning]) -> Vec<String> {
    warnings.iter().map(pack_warning_text).collect()
}

pub(super) fn format_keep_out_zones(zones: &[KeepOutZone]) -> String {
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

pub(super) fn slicer_name(slicer: Slicer) -> &'static str {
    match slicer {
        Slicer::PrusaSlicer => "prusaslicer",
        Slicer::OrcaSlicer => "orcaslicer",
    }
}

pub(super) fn layout_name(layout: Layout) -> &'static str {
    match layout {
        Layout::PerPlate => "per-plate",
        Layout::Multi => "multi",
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
        let mut rows = ::csv::Reader::from_reader(text.as_bytes());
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
        let mut rows = ::csv::Reader::from_reader(text.as_bytes());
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
