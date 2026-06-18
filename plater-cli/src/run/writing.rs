use anyhow::{Context, Result};
use camino::{Utf8Path, Utf8PathBuf};

use crate::config::{Layout, Slicer};
use crate::output::control::{OutputReplacement, OutputSet, clean_outputs, remove_for_overwrite};
use crate::output::paths::{multi_bed_file, per_plate_file};
use crate::progress::CliProgressEvent;

use super::emit_progress;
use super::packing::PackedSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum OutputFormat {
    PerPlate,
    PrusaSlicerMulti,
    OrcaSlicerMulti,
}

impl OutputFormat {
    pub(super) fn from_target(slicer: Slicer, layout: Layout) -> Self {
        match (slicer, layout) {
            (_, Layout::PerPlate) => Self::PerPlate,
            (Slicer::PrusaSlicer, Layout::Multi) => Self::PrusaSlicerMulti,
            (Slicer::OrcaSlicer, Layout::Multi) => Self::OrcaSlicerMulti,
        }
    }
}

pub(super) fn write_packed_set(
    packed: &PackedSet,
    merged: &crate::config::ResolvedConfig,
    project_dir: &Utf8PathBuf,
    output_format: OutputFormat,
    replacement: OutputReplacement,
    quiet: bool,
) -> Result<()> {
    if replacement.clean_output {
        clean_outputs(
            &merged.defaults.output_dir,
            project_dir,
            &[OutputSet {
                printer: packed.set.printer.clone(),
                set: packed.set.name.clone(),
            }],
        )?;
    }

    let single_file_output_path = multi_bed_file(
        &merged.defaults.output_dir,
        &packed.set.printer,
        &packed.set.name,
    );

    match output_format {
        OutputFormat::PerPlate => {
            for plate in &packed.result.plates {
                let path = per_plate_file(
                    &merged.defaults.output_dir,
                    &packed.set.printer,
                    &packed.set.name,
                    plate.index,
                );
                if replacement.overwrite {
                    remove_for_overwrite(&merged.defaults.output_dir, &path)?;
                }
                emit_progress(quiet, CliProgressEvent::OutputWriteStarted { path: &path })?;
                plater_core::write_single_plate_3mf(&path, &packed.result.parts, plate)
                    .with_context(|| format!("failed to write {}", path))?;
            }
        }
        OutputFormat::PrusaSlicerMulti => {
            if replacement.overwrite {
                remove_for_overwrite(&merged.defaults.output_dir, &single_file_output_path)?;
            }
            emit_progress(
                quiet,
                CliProgressEvent::OutputWriteStarted {
                    path: &single_file_output_path,
                },
            )?;
            plater_core::write_prusa_multibed_3mf(
                &single_file_output_path,
                &packed.result.parts,
                &packed.result.plates,
                packed.printer.bed,
            )
            .with_context(|| format!("failed to write {}", single_file_output_path))?;
        }
        OutputFormat::OrcaSlicerMulti => {
            if replacement.overwrite {
                remove_for_overwrite(&merged.defaults.output_dir, &single_file_output_path)?;
            }
            emit_progress(
                quiet,
                CliProgressEvent::OutputWriteStarted {
                    path: &single_file_output_path,
                },
            )?;
            plater_core::write_orca_multibed_3mf(
                &single_file_output_path,
                &packed.result.parts,
                &packed.result.plates,
                packed.printer.bed,
            )
            .with_context(|| format!("failed to write {}", single_file_output_path))?;
        }
    }

    print!(
        "{}",
        crate::report::pack_report(
            &packed.set.name,
            packed.result.plates.len(),
            &packed.result.warnings,
        )
    );
    emit_progress(
        quiet,
        CliProgressEvent::SetCompleted {
            set_name: &packed.set.name,
            plate_count: packed.result.plates.len(),
            elapsed_seconds: packed.elapsed_seconds,
        },
    )?;

    Ok(())
}

pub(super) fn plate_output_paths(
    output_dir: &Utf8Path,
    output_format: OutputFormat,
    packed: &PackedSet,
) -> Vec<Utf8PathBuf> {
    match output_format {
        OutputFormat::PerPlate => packed
            .result
            .plates
            .iter()
            .map(|plate| {
                per_plate_file(
                    output_dir,
                    &packed.set.printer,
                    &packed.set.name,
                    plate.index,
                )
            })
            .collect(),
        OutputFormat::PrusaSlicerMulti | OutputFormat::OrcaSlicerMulti => {
            let path = multi_bed_file(output_dir, &packed.set.printer, &packed.set.name);
            packed.result.plates.iter().map(|_| path.clone()).collect()
        }
    }
}
