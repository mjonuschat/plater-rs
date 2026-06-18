use std::{
    collections::VecDeque,
    fs,
    sync::{Arc, Mutex},
    time::Instant,
};

use anyhow::{Context, Result, bail};
use camino::Utf8PathBuf;
use chrono::Local;
use clap::{CommandFactory, Parser};
use plater_core::{BedSize, PackProgress, PackResult, PrinterProfile, ResolvedPart};
use rayon::{ThreadPool, ThreadPoolBuilder};

use crate::args::{Args, Command};
use crate::config::{
    CliOverrides, Layout, ResolvedSetConfig, Slicer, SourceConfig, load_project_config,
    merge_configs, set_model_transform,
};
use crate::discover::{discover_manifest, discover_set};
use crate::errors::{self, CliResult};
use crate::global_config::{GlobalConfigRequest, load_global_config, system_config_search_dirs};
use crate::output_control::{OutputReplacement, OutputSet, clean_outputs, remove_for_overwrite};
use crate::placement_report::{
    PlacementReportContext, PlacementReportSet, SourceKind, preflight_report_output,
    resolve_report_request, write_placement_report,
};
use crate::progress::{CliProgressEvent, render_progress};
use crate::report::dry_run_report;

/// Parses process arguments and executes the CLI command.
pub fn run_from_env() -> CliResult<()> {
    run(Args::parse())
}

/// Executes the CLI command using already-parsed arguments.
///
/// `--dry-run` stops after config resolution and discovery. A normal run loads meshes, extracts
/// footprints, packs each selected set, and writes one 3MF file per produced plate.
pub fn run(args: Args) -> CliResult<()> {
    if let Some(command) = args.command {
        return run_command(command).map_err(errors::environment);
    }

    let command_started = Instant::now();
    let project_config_path =
        resolve_project_config_path(args.project_config_path.clone()).map_err(errors::usage)?;
    let project_dir = project_config_path
        .parent()
        .map(Utf8PathBuf::from)
        .unwrap_or_else(|| ".".into());
    let project_text = read_to_string(&project_config_path).map_err(errors::usage)?;
    let project = load_project_config(&project_text).map_err(errors::usage)?;

    let global_request = if args.no_global_config {
        GlobalConfigRequest::Disabled
    } else if let Some(path) = args.global_config.clone() {
        GlobalConfigRequest::Explicit(path)
    } else {
        GlobalConfigRequest::Auto
    };
    let global =
        load_global_config(global_request, &system_config_search_dirs()).map_err(errors::usage)?;

    let merged = merge_configs(
        global,
        project,
        CliOverrides {
            output_dir: args.output_dir.clone(),
            slicer: args.slicer,
            layout: args.layout,
        },
    )
    .map_err(errors::usage)?;
    let output_format = OutputFormat::from_target(merged.defaults.slicer, merged.defaults.layout);
    let report_request =
        resolve_report_request(&merged.defaults.output_dir, args.placement_report.clone())
            .map_err(errors::usage)?;
    if args.dry_run && report_request.is_some() {
        return Err(errors::usage(anyhow::anyhow!(
            "--placement-report cannot be used with --dry-run"
        )));
    }
    preflight_report_output(
        report_request.as_ref(),
        &merged.defaults.output_dir,
        args.overwrite,
    )
    .map_err(errors::output)?;

    let selected_sets: Vec<_> = if let Some(name) = args.selected_set.as_ref() {
        let matching: Vec<_> = merged
            .sets
            .iter()
            .filter(|set| &set.name == name)
            .cloned()
            .collect();
        if matching.is_empty() {
            return Err(errors::usage(anyhow::anyhow!(
                "selected set was not found: {name}"
            )));
        }
        matching
    } else {
        merged.sets.clone()
    };

    let mut discovered = Vec::new();
    for (index, set) in selected_sets.into_iter().enumerate() {
        let set_transform = set_model_transform(&merged.defaults, &set).map_err(errors::usage)?;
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
        .with_context(|| format!("failed to discover set {}", set.name))
        .map_err(errors::usage)?;
        discovered.push(DiscoveredSet { index, set, parts });
    }

    if args.dry_run {
        let rows = discovered
            .iter()
            .map(|row| (row.set.clone(), row.parts.clone()))
            .collect::<Vec<_>>();
        print!("{}", dry_run_report(&merged, &rows));
        return Ok(());
    }

    let packing_pool = build_packing_pool(args.threads).map_err(errors::environment)?;
    let thread_count = packing_pool.current_num_threads();
    let packed_sets = packing_pool
        .install(|| pack_discovered_sets(discovered, &merged, args.concurrency, args.quiet))
        .map_err(errors::packing)?;

    let replacement = OutputReplacement {
        overwrite: args.overwrite,
        clean_output: args.clean_output,
    };

    if replacement.clean_output {
        let output_sets = packed_sets
            .iter()
            .map(|packed| OutputSet {
                printer: packed.set.printer.clone(),
                set: packed.set.name.clone(),
            })
            .collect::<Vec<_>>();
        clean_outputs(&merged.defaults.output_dir, &project_dir, &output_sets)
            .map_err(errors::output)?;
    }

    for packed in &packed_sets {
        let set_output_dir = merged
            .defaults
            .output_dir
            .join(&packed.set.printer)
            .join(&packed.set.name);
        let single_file_output_path = merged
            .defaults
            .output_dir
            .join(&packed.set.printer)
            .join(format!("{}.3mf", packed.set.name));

        match output_format {
            OutputFormat::PerPlate => {
                for plate in &packed.result.plates {
                    let path = set_output_dir.join(format!("plate_{:03}.3mf", plate.index));
                    if replacement.overwrite {
                        remove_for_overwrite(&merged.defaults.output_dir, &path)
                            .map_err(errors::output)?;
                    }
                    emit_progress(
                        args.quiet,
                        CliProgressEvent::OutputWriteStarted { path: &path },
                    )
                    .map_err(errors::environment)?;
                    plater_core::write_single_plate_3mf(&path, &packed.result.parts, plate)
                        .with_context(|| format!("failed to write {}", path))
                        .map_err(errors::output)?;
                }
            }
            OutputFormat::PrusaSlicerMulti => {
                if replacement.overwrite {
                    remove_for_overwrite(&merged.defaults.output_dir, &single_file_output_path)
                        .map_err(errors::output)?;
                }
                emit_progress(
                    args.quiet,
                    CliProgressEvent::OutputWriteStarted {
                        path: &single_file_output_path,
                    },
                )
                .map_err(errors::environment)?;
                plater_core::write_prusa_multibed_3mf(
                    &single_file_output_path,
                    &packed.result.parts,
                    &packed.result.plates,
                    packed.printer_bed,
                )
                .with_context(|| format!("failed to write {}", single_file_output_path))
                .map_err(errors::output)?;
            }
            OutputFormat::OrcaSlicerMulti => {
                if replacement.overwrite {
                    remove_for_overwrite(&merged.defaults.output_dir, &single_file_output_path)
                        .map_err(errors::output)?;
                }
                emit_progress(
                    args.quiet,
                    CliProgressEvent::OutputWriteStarted {
                        path: &single_file_output_path,
                    },
                )
                .map_err(errors::environment)?;
                plater_core::write_orca_multibed_3mf(
                    &single_file_output_path,
                    &packed.result.parts,
                    &packed.result.plates,
                    packed.printer_bed,
                )
                .with_context(|| format!("failed to write {}", single_file_output_path))
                .map_err(errors::output)?;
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
            args.quiet,
            CliProgressEvent::SetCompleted {
                set_name: &packed.set.name,
                plate_count: packed.result.plates.len(),
                elapsed_seconds: packed.elapsed_seconds,
            },
        )
        .map_err(errors::environment)?;
    }

    if let Some(report_request) = &report_request {
        if args.overwrite {
            remove_for_overwrite(&merged.defaults.output_dir, &report_request.path)
                .map_err(errors::output)?;
        }

        let report_sets = packed_sets
            .iter()
            .map(|packed| {
                let usable_rect = packed
                    .printer
                    .usable_rect()
                    .map_err(anyhow::Error::msg)
                    .with_context(|| format!("invalid printer profile {}", packed.set.printer))?;
                Ok(PlacementReportSet {
                    index: packed.index,
                    name: &packed.set.name,
                    printer: &packed.set.printer,
                    bed: packed.printer_bed,
                    usable_rect,
                    keep_out_zones: packed.printer.constraints.keep_out_zones.clone(),
                    spacing: merged.defaults.spacing,
                    source_kind: source_kind(&packed.set.source),
                    elapsed_seconds: packed.elapsed_seconds,
                    warnings: packed.result.warnings.clone(),
                    parts: &packed.result.parts,
                    plates: &packed.result.plates,
                    plate_output_paths: plate_output_paths(
                        &merged.defaults.output_dir,
                        output_format,
                        packed,
                    ),
                })
            })
            .collect::<Result<Vec<_>>>()
            .map_err(errors::usage)?;

        let context = PlacementReportContext {
            tool_version: env!("CARGO_PKG_VERSION"),
            generated_at: Local::now().to_rfc3339(),
            thread_count,
            slicer: merged.defaults.slicer,
            layout: merged.defaults.layout,
            output_dir: &merged.defaults.output_dir,
            selected_sets: packed_sets
                .iter()
                .map(|packed| packed.set.name.clone())
                .collect(),
            sets: report_sets,
        };

        write_placement_report(&report_request.path, report_request.format, &context)
            .map_err(errors::output)?;
    }

    emit_progress(
        args.quiet,
        CliProgressEvent::CommandCompleted {
            elapsed_seconds: command_started.elapsed().as_secs_f64(),
        },
    )
    .map_err(errors::environment)?;

    Ok(())
}

fn run_command(command: Command) -> Result<()> {
    match command {
        Command::Completions { shell } => {
            let mut command = Args::command();
            let name = command.get_name().to_owned();
            clap_complete::generate(shell, &mut command, name, &mut std::io::stdout());
            Ok(())
        }
    }
}

fn emit_progress(quiet: bool, event: CliProgressEvent<'_>) -> Result<()> {
    if quiet {
        Ok(())
    } else {
        render_progress(event).map_err(anyhow::Error::from)
    }
}

fn resolve_project_config_path(path: Option<Utf8PathBuf>) -> Result<Utf8PathBuf> {
    if let Some(path) = path {
        return Ok(path);
    }

    let plater = Utf8PathBuf::from("plater.toml");
    let prints = Utf8PathBuf::from("prints.toml");
    match (plater.exists(), prints.exists()) {
        (true, false) => Ok(plater),
        (false, true) => Ok(prints),
        (true, true) => bail!(
            "PROJECT_CONFIG was not provided and both plater.toml and prints.toml exist; pass one explicitly"
        ),
        (false, false) => {
            bail!("PROJECT_CONFIG was not provided and neither plater.toml nor prints.toml exists")
        }
    }
}

fn pack_discovered_sets(
    discovered: Vec<DiscoveredSet>,
    merged: &crate::config::ResolvedConfig,
    concurrency: usize,
    quiet: bool,
) -> Result<Vec<PackedSet>> {
    if concurrency == 1 || discovered.len() <= 1 {
        return discovered
            .into_iter()
            .map(|set| pack_one_set(merged, set, quiet))
            .collect();
    }

    pack_discovered_sets_parallel(discovered, merged, concurrency, quiet)
}

fn build_packing_pool(threads: Option<usize>) -> Result<ThreadPool> {
    let mut builder = ThreadPoolBuilder::new();
    if let Some(count) = threads {
        builder = builder.num_threads(count);
    }
    builder
        .build()
        .context("could not initialize packing worker pool")
}

fn pack_discovered_sets_parallel(
    discovered: Vec<DiscoveredSet>,
    merged: &crate::config::ResolvedConfig,
    concurrency: usize,
    quiet: bool,
) -> Result<Vec<PackedSet>> {
    let worker_count = concurrency.min(discovered.len());
    let queue = Arc::new(Mutex::new(
        discovered.into_iter().collect::<VecDeque<DiscoveredSet>>(),
    ));
    let results = Arc::new(Mutex::new(Vec::new()));

    rayon::scope(|scope| {
        for _ in 0..worker_count {
            let queue = Arc::clone(&queue);
            let results = Arc::clone(&results);
            scope.spawn(move |_| {
                loop {
                    let next = queue.lock().unwrap().pop_front();
                    let Some(discovered_set) = next else {
                        break;
                    };
                    let index = discovered_set.index;
                    let result = pack_one_set(merged, discovered_set, quiet);
                    results.lock().unwrap().push((index, result));
                }
            });
        }
    });

    let results = Arc::try_unwrap(results)
        .expect("all worker result handles should be dropped")
        .into_inner()
        .expect("worker result mutex should not be poisoned");
    order_parallel_results(results)
}

fn pack_one_set(
    merged: &crate::config::ResolvedConfig,
    discovered_set: DiscoveredSet,
    quiet: bool,
) -> Result<PackedSet> {
    let set = discovered_set.set;
    let parts = discovered_set.parts;
    let printer_config = &merged.printers[&set.printer];
    let printer = printer_config
        .to_profile(&set.printer)
        .with_context(|| format!("invalid printer profile {}", set.printer))?;
    let printer_bed = printer.bed;
    let set_started = Instant::now();
    let file_count = parts.len();
    let instance_count = parts.iter().map(|part| part.quantity).sum::<usize>();
    emit_progress(
        quiet,
        CliProgressEvent::SetStarted {
            set_name: &set.name,
            file_count,
            instance_count,
        },
    )?;

    let request = plater_core::PackRequest {
        set_name: set.name.clone(),
        printer: printer.clone(),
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
            let _ = emit_progress(
                quiet,
                CliProgressEvent::PartPrepared {
                    set_name: &set.name,
                    current,
                    total,
                    display_name: &display_name,
                },
            );
        }
        PackProgress::PackingStarted { instance_count } => {
            let _ = emit_progress(
                quiet,
                CliProgressEvent::PackingStarted {
                    set_name: &set.name,
                    instance_count,
                },
            );
        }
        PackProgress::PlacementStarted {
            current,
            total,
            display_name,
        } => {
            let _ = emit_progress(
                quiet,
                CliProgressEvent::PlacementStarted {
                    set_name: &set.name,
                    current,
                    total,
                    display_name: &display_name,
                },
            );
        }
    })
    .with_context(|| format!("failed to pack set {}", set.name))?;

    Ok(PackedSet {
        index: discovered_set.index,
        set,
        printer,
        printer_bed,
        result,
        elapsed_seconds: set_started.elapsed().as_secs_f64(),
    })
}

fn order_parallel_results<T>(mut results: Vec<(usize, Result<T>)>) -> Result<Vec<T>> {
    results.sort_by_key(|(index, _)| *index);

    let mut ordered = Vec::with_capacity(results.len());
    for (_, result) in results {
        ordered.push(result?);
    }

    Ok(ordered)
}

#[derive(Debug)]
struct DiscoveredSet {
    index: usize,
    set: ResolvedSetConfig,
    parts: Vec<ResolvedPart>,
}

#[derive(Debug)]
struct PackedSet {
    index: usize,
    set: ResolvedSetConfig,
    printer: PrinterProfile,
    printer_bed: BedSize,
    result: PackResult,
    elapsed_seconds: f64,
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

fn plate_output_paths(
    output_dir: &Utf8PathBuf,
    output_format: OutputFormat,
    packed: &PackedSet,
) -> Vec<Utf8PathBuf> {
    match output_format {
        OutputFormat::PerPlate => packed
            .result
            .plates
            .iter()
            .map(|plate| {
                output_dir
                    .join(&packed.set.printer)
                    .join(&packed.set.name)
                    .join(format!("plate_{:03}.3mf", plate.index))
            })
            .collect(),
        OutputFormat::PrusaSlicerMulti | OutputFormat::OrcaSlicerMulti => {
            let path = output_dir
                .join(&packed.set.printer)
                .join(format!("{}.3mf", packed.set.name));
            packed.result.plates.iter().map(|_| path.clone()).collect()
        }
    }
}

fn source_kind(source: &SourceConfig) -> SourceKind {
    match source {
        SourceConfig::Directories { .. } => SourceKind::Directories,
        SourceConfig::Manifest { .. } => SourceKind::Manifest,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordered_results_report_lowest_index_error() {
        let results = vec![
            (1, Ok("later")),
            (0, Err(anyhow::anyhow!("first failure"))),
            (2, Err(anyhow::anyhow!("second failure"))),
        ];

        let error = order_parallel_results(results).unwrap_err();

        assert!(error.to_string().contains("first failure"));
    }

    #[test]
    fn ordered_results_return_values_by_index() {
        let results = vec![(2, Ok("third")), (0, Ok("first")), (1, Ok("second"))];

        let ordered = order_parallel_results(results).unwrap();

        assert_eq!(ordered, vec!["first", "second", "third"]);
    }
}
