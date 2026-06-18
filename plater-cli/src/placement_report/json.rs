use anyhow::{Context, Result};
use camino::Utf8Path;
use serde::Serialize;

use super::{
    PlacementReportContext, PlacementReportSet, instance_rows, layout_name, rendered_warnings,
    slicer_name,
};

pub(super) fn write_json_report(
    path: &Utf8Path,
    context: &PlacementReportContext<'_>,
) -> Result<()> {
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

    let file = std::fs::File::create(path)
        .with_context(|| format!("failed to create placement report: {path}"))?;
    serde_json::to_writer_pretty(file, &report)
        .with_context(|| format!("failed to write placement report: {path}"))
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
