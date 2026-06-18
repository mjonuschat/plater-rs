use anyhow::{Context, Result};
use camino::Utf8Path;
use serde::Serialize;

use super::{
    PlacementReportContext, PlacementReportSet, format_keep_out_zones, instance_rows, layout_name,
    rendered_warnings, slicer_name,
};

pub(super) fn write_csv_report(
    path: &Utf8Path,
    context: &PlacementReportContext<'_>,
) -> Result<()> {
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
