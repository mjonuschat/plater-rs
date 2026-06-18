use anyhow::{Context, Result};

use crate::config::SourceConfig;
use crate::placement_report::{
    PlacementReportFailedSet, PlacementReportSet, PlacementReportSuccessSet, SourceKind,
};

use super::packing::{PackedSet, SetOutcome};
use super::writing::{OutputFormat, plate_output_paths};

pub(super) fn placement_report_set_for_outcome<'a>(
    outcome: &'a SetOutcome,
    merged: &crate::config::ResolvedConfig,
    output_format: OutputFormat,
) -> Result<PlacementReportSet<'a>> {
    match outcome {
        SetOutcome::Success(packed) => Ok(PlacementReportSet::Success(
            placement_report_success_set(packed, merged, output_format)?,
        )),
        SetOutcome::Failed(failed) => Ok(PlacementReportSet::Failed(PlacementReportFailedSet {
            index: failed.index,
            name: failed.set.name.clone(),
            printer: failed.set.printer.clone(),
            source_kind: source_kind(&failed.set.source),
            error_kind: failed.kind.as_str().to_owned(),
            error_message: failed.message.clone(),
        })),
    }
}

pub(super) fn placement_report_success_set<'a>(
    packed: &'a PackedSet,
    merged: &crate::config::ResolvedConfig,
    output_format: OutputFormat,
) -> Result<PlacementReportSuccessSet<'a>> {
    let usable_rect = packed
        .printer
        .usable_rect()
        .map_err(anyhow::Error::msg)
        .with_context(|| format!("invalid printer profile {}", packed.set.printer))?;

    Ok(PlacementReportSuccessSet {
        index: packed.index,
        name: &packed.set.name,
        printer: &packed.set.printer,
        bed: packed.printer.bed,
        usable_rect,
        keep_out_zones: packed.printer.constraints.keep_out_zones.clone(),
        spacing: merged.defaults.spacing,
        source_kind: source_kind(&packed.set.source),
        elapsed_seconds: packed.elapsed_seconds,
        warnings: packed.result.warnings.clone(),
        parts: &packed.result.parts,
        plates: &packed.result.plates,
        plate_output_paths: plate_output_paths(&merged.defaults.output_dir, output_format, packed),
    })
}

fn source_kind(source: &SourceConfig) -> SourceKind {
    match source {
        SourceConfig::Directories { .. } => SourceKind::Directories,
        SourceConfig::Manifest { .. } => SourceKind::Manifest,
    }
}
