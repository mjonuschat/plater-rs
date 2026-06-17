use std::{fs, time::Instant};

use anyhow::{Context, Result, bail};
use camino::Utf8PathBuf;
use clap::Parser;
use plater_core::PackProgress;

use crate::args::Args;
use crate::config::{
    CliOverrides, Layout, Slicer, SourceConfig, load_project_config, merge_configs,
    set_model_transform,
};
use crate::discover::{discover_manifest, discover_set};
use crate::global_config::{GlobalConfigRequest, load_global_config, system_config_search_dirs};
use crate::progress::{CliProgressEvent, render_progress};
use crate::report::dry_run_report;

/// Parses process arguments and executes the CLI command.
pub fn run_from_env() -> Result<()> {
    run(Args::parse())
}

/// Executes the CLI command using already-parsed arguments.
///
/// `--dry-run` stops after config resolution and discovery. A normal run loads meshes, extracts
/// footprints, packs each selected set, and writes one 3MF file per produced plate.
pub fn run(args: Args) -> Result<()> {
    let command_started = Instant::now();
    let project_dir = args
        .project_config_path
        .parent()
        .map(Utf8PathBuf::from)
        .unwrap_or_else(|| ".".into());
    let project_text = read_to_string(&args.project_config_path)?;
    let project = load_project_config(&project_text)?;

    let global_request = if args.no_global_config {
        GlobalConfigRequest::Disabled
    } else if let Some(path) = args.global_config.clone() {
        GlobalConfigRequest::Explicit(path)
    } else {
        GlobalConfigRequest::Auto
    };
    let global = load_global_config(global_request, &system_config_search_dirs())?;

    let merged = merge_configs(
        global,
        project,
        CliOverrides {
            output_dir: args.output_dir.clone(),
            slicer: args.slicer,
            layout: args.layout,
        },
    )?;
    let output_format = OutputFormat::from_target(merged.defaults.slicer, merged.defaults.layout);

    let selected_sets: Vec<_> = if let Some(name) = args.selected_set.as_ref() {
        let matching: Vec<_> = merged
            .sets
            .iter()
            .filter(|set| &set.name == name)
            .cloned()
            .collect();
        if matching.is_empty() {
            bail!("selected set was not found: {name}");
        }
        matching
    } else {
        merged.sets.clone()
    };

    let mut discovered = Vec::new();
    for set in selected_sets {
        let set_transform = set_model_transform(&merged.defaults, &set)?;
        let parts = match &set.source {
            SourceConfig::Directories { directories } => {
                let directories = resolve_directories(&project_dir, directories);
                discover_set(&directories, &set.include, &set.exclude, set_transform)
            }
            SourceConfig::Manifest { path } => {
                let manifest_path = resolve_path(&project_dir, path);
                discover_manifest(&manifest_path, set_transform)
            }
        }
        .with_context(|| format!("failed to discover set {}", set.name))?;
        discovered.push((set, parts));
    }

    if args.dry_run {
        print!("{}", dry_run_report(&merged, &discovered));
        return Ok(());
    }

    for (set, parts) in discovered {
        let printer_config = &merged.printers[&set.printer];
        let printer_bed = plater_core::BedSize {
            x: printer_config.bed.x,
            y: printer_config.bed.y,
        };
        let set_started = Instant::now();
        let file_count = parts.len();
        let instance_count = parts.iter().map(|part| part.quantity).sum::<usize>();
        render_progress(CliProgressEvent::SetStarted {
            set_name: &set.name,
            file_count,
            instance_count,
        })?;

        let request = plater_core::PackRequest {
            set_name: set.name.clone(),
            printer: plater_core::PrinterProfile {
                name: set.printer.clone(),
                bed: printer_bed,
            },
            spacing: merged.defaults.spacing,
            rotation_step: merged.defaults.placement_rotation_step_degrees.into(),
            parts,
        };

        let result = plater_core::pack_with_progress(request, &|event| match event {
            PackProgress::PartPrepared {
                current,
                total,
                display_name,
            } => {
                let _ = render_progress(CliProgressEvent::PartPrepared {
                    current,
                    total,
                    display_name: &display_name,
                });
            }
            PackProgress::PackingStarted { instance_count } => {
                let _ = render_progress(CliProgressEvent::PackingStarted { instance_count });
            }
            PackProgress::PlacementStarted {
                current,
                total,
                display_name,
            } => {
                let _ = render_progress(CliProgressEvent::PlacementStarted {
                    current,
                    total,
                    display_name: &display_name,
                });
            }
        })
        .with_context(|| format!("failed to pack set {}", set.name))?;
        let set_output_dir = merged
            .defaults
            .output_dir
            .join(&set.printer)
            .join(&set.name);
        let single_file_output_path = merged
            .defaults
            .output_dir
            .join(&set.printer)
            .join(format!("{}.3mf", set.name));

        match output_format {
            OutputFormat::PerPlate => {
                for plate in &result.plates {
                    let path = set_output_dir.join(format!("plate_{:03}.3mf", plate.index));
                    render_progress(CliProgressEvent::OutputWriteStarted { path: &path })?;
                    plater_core::write_plate_3mf(&path, &result.parts, plate)
                        .with_context(|| format!("failed to write {}", path))?;
                }
            }
            OutputFormat::PrusaSlicerMulti => {
                render_progress(CliProgressEvent::OutputWriteStarted {
                    path: &single_file_output_path,
                })?;
                plater_core::write_multibed_3mf(
                    &single_file_output_path,
                    &result.parts,
                    &result.plates,
                    printer_bed,
                )
                .with_context(|| format!("failed to write {}", single_file_output_path))?;
            }
            OutputFormat::OrcaSlicerMulti => {
                bail!("orcaslicer multi-plate output is not implemented yet");
            }
        }

        print!(
            "{}",
            crate::report::pack_report(&set.name, result.plates.len(), &result.warnings)
        );
        render_progress(CliProgressEvent::SetCompleted {
            set_name: &set.name,
            plate_count: result.plates.len(),
            elapsed_seconds: set_started.elapsed().as_secs_f64(),
        })?;
    }

    render_progress(CliProgressEvent::CommandCompleted {
        elapsed_seconds: command_started.elapsed().as_secs_f64(),
    })?;

    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OutputFormat {
    PerPlate,
    PrusaSlicerMulti,
    OrcaSlicerMulti,
}

impl OutputFormat {
    fn from_target(slicer: Slicer, layout: Layout) -> Self {
        match (slicer, layout) {
            (_, Layout::PerPlate) => Self::PerPlate,
            (Slicer::PrusaSlicer, Layout::Multi) => Self::PrusaSlicerMulti,
            (Slicer::OrcaSlicer, Layout::Multi) => Self::OrcaSlicerMulti,
        }
    }
}

fn read_to_string(path: &Utf8PathBuf) -> Result<String> {
    fs::read_to_string(path).with_context(|| format!("config file cannot be read: {path}"))
}

fn resolve_directories(base: &Utf8PathBuf, directories: &[Utf8PathBuf]) -> Vec<Utf8PathBuf> {
    directories
        .iter()
        .map(|directory| resolve_path(base, directory))
        .collect()
}

fn resolve_path(base: &Utf8PathBuf, path: &Utf8PathBuf) -> Utf8PathBuf {
    if path.is_absolute() {
        path.clone()
    } else {
        base.join(path)
    }
}
