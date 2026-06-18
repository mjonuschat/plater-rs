mod completions;
mod config;
mod discovery;
mod packing;
mod reports;
mod writing;

use std::time::Instant;

use anyhow::Result;
use camino::Utf8PathBuf;
use chrono::Local;
use clap::Parser;

use crate::args::{Args, Command};
use crate::errors::{self, CliResult};
use crate::output::control::{OutputReplacement, remove_for_overwrite};
use crate::placement_report::{
    PlacementReportContext, PlacementReportSet, preflight_report_output, resolve_report_request,
    write_placement_report,
};
use crate::progress::{CliProgressEvent, render_progress};
use crate::report::dry_run_report;

use self::config::resolve_config;
use self::discovery::discover_one_set;
use self::packing::{
    FailedSet, SetOutcome, build_packing_pool, final_failure_kind, outcome_index,
    pack_discovered_sets, pack_discovered_sets_best_effort,
};
use self::reports::{placement_report_set_for_outcome, placement_report_success_set};
use self::writing::{OutputFormat, write_packed_set};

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
    let (project_config_path, merged) = resolve_config(&args).map_err(errors::usage)?;
    let project_dir = project_config_path
        .parent()
        .map(Utf8PathBuf::from)
        .unwrap_or_else(|| ".".into());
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
    let selected_set_names = selected_sets
        .iter()
        .map(|set| set.name.clone())
        .collect::<Vec<_>>();

    let mut discovered = Vec::new();
    let mut outcomes = Vec::new();
    for (index, set) in selected_sets.into_iter().enumerate() {
        let failure_set = set.clone();
        match discover_one_set(index, &project_dir, &merged.defaults, set) {
            Ok(discovered_set) => discovered.push(discovered_set),
            Err(error) if args.keep_going && !args.dry_run => {
                outcomes.push(SetOutcome::Failed(FailedSet {
                    index,
                    set: failure_set,
                    kind: errors::ExitKind::Usage,
                    message: format!("{error:#}"),
                }));
            }
            Err(error) => return Err(errors::usage(error)),
        }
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

    if args.keep_going {
        outcomes.extend(packing_pool.install(|| {
            pack_discovered_sets_best_effort(discovered, &merged, args.concurrency, args.quiet)
        }));

        let replacement = OutputReplacement {
            overwrite: args.overwrite,
            clean_output: args.clean_output,
        };
        let mut written_outcomes = Vec::with_capacity(outcomes.len());
        for outcome in outcomes {
            match outcome {
                SetOutcome::Success(packed) => {
                    match write_packed_set(
                        &packed,
                        &merged,
                        &project_dir,
                        output_format,
                        replacement,
                        args.quiet,
                    ) {
                        Ok(()) => written_outcomes.push(SetOutcome::Success(packed)),
                        Err(error) => written_outcomes.push(SetOutcome::Failed(FailedSet {
                            index: packed.index,
                            set: packed.set.clone(),
                            kind: errors::ExitKind::Output,
                            message: format!("{error:#}"),
                        })),
                    }
                }
                SetOutcome::Failed(failed) => written_outcomes.push(SetOutcome::Failed(failed)),
            }
        }
        written_outcomes.sort_by_key(outcome_index);

        let failures = written_outcomes
            .iter()
            .filter_map(|outcome| match outcome {
                SetOutcome::Failed(failed) => Some(failed),
                SetOutcome::Success(_) => None,
            })
            .collect::<Vec<_>>();
        for failed in &failures {
            eprintln!("Set {} failed: {}", failed.set.name, failed.message);
        }

        if let Some(report_request) = &report_request {
            if args.overwrite {
                remove_for_overwrite(&merged.defaults.output_dir, &report_request.path)
                    .map_err(errors::output)?;
            }

            let report_sets = written_outcomes
                .iter()
                .map(|outcome| placement_report_set_for_outcome(outcome, &merged, output_format))
                .collect::<Result<Vec<_>>>()
                .map_err(errors::usage)?;

            let context = PlacementReportContext {
                tool_version: env!("CARGO_PKG_VERSION"),
                generated_at: Local::now().to_rfc3339(),
                thread_count,
                slicer: merged.defaults.slicer,
                layout: merged.defaults.layout,
                output_dir: &merged.defaults.output_dir,
                selected_sets: selected_set_names,
                sets: report_sets,
            };

            write_placement_report(&report_request.path, report_request.format, &context)
                .map_err(errors::output)?;
        }

        if !failures.is_empty() {
            return Err(crate::errors::CliError::new(
                final_failure_kind(&failures),
                anyhow::anyhow!("{} set(s) failed", failures.len()),
            ));
        }

        emit_progress(
            args.quiet,
            CliProgressEvent::CommandCompleted {
                elapsed_seconds: command_started.elapsed().as_secs_f64(),
            },
        )
        .map_err(errors::environment)?;

        return Ok(());
    }

    let packed_sets = packing_pool
        .install(|| pack_discovered_sets(discovered, &merged, args.concurrency, args.quiet))
        .map_err(errors::packing)?;

    let replacement = OutputReplacement {
        overwrite: args.overwrite,
        clean_output: args.clean_output,
    };

    for packed in &packed_sets {
        write_packed_set(
            packed,
            &merged,
            &project_dir,
            output_format,
            replacement,
            args.quiet,
        )
        .map_err(errors::output)?;
    }

    if let Some(report_request) = &report_request {
        if args.overwrite {
            remove_for_overwrite(&merged.defaults.output_dir, &report_request.path)
                .map_err(errors::output)?;
        }

        let report_sets = packed_sets
            .iter()
            .map(|packed| {
                placement_report_success_set(packed, &merged, output_format)
                    .map(PlacementReportSet::Success)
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
            selected_sets: selected_set_names,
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
            completions::write_completions(shell);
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
