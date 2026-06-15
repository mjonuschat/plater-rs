use std::fs;

use anyhow::{Context, Result, bail};
use camino::Utf8PathBuf;
use clap::Parser;

use crate::args::Args;
use crate::config::{CliOverrides, SourceConfig, load_project_config, merge_configs};
use crate::discover::discover_set;
use crate::report::dry_run_report;

/// Parses process arguments and executes the CLI command.
pub fn run_from_env() -> Result<()> {
    run(Args::parse())
}

/// Executes the CLI command using already-parsed arguments.
///
/// This foundation slice supports only `--dry-run`; full packing returns an actionable error.
pub fn run(args: Args) -> Result<()> {
    let project_dir = args
        .project_config_path
        .parent()
        .map(Utf8PathBuf::from)
        .unwrap_or_else(|| ".".into());
    let project_text = read_to_string(&args.project_config_path)?;
    let project = load_project_config(&project_text)?;

    let global = if args.no_global_config {
        None
    } else if let Some(path) = args.global_config.as_ref() {
        Some(load_project_config(&read_to_string(path)?)?)
    } else {
        None
    };

    let merged = merge_configs(
        global,
        project,
        CliOverrides {
            output_dir: args.output_dir.clone(),
        },
    )?;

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
        let SourceConfig::Directories { directories } = &set.source;
        let directories = resolve_directories(&project_dir, directories);
        let parts = discover_set(&directories, &set.include, &set.exclude)
            .with_context(|| format!("failed to discover set {}", set.name))?;
        discovered.push((set, parts));
    }

    if args.dry_run {
        print!("{}", dry_run_report(&merged, &discovered));
        return Ok(());
    }

    bail!("full packing is not available yet; run with --dry-run until the core pipeline lands")
}

fn read_to_string(path: &Utf8PathBuf) -> Result<String> {
    fs::read_to_string(path).with_context(|| format!("config file cannot be read: {path}"))
}

fn resolve_directories(base: &Utf8PathBuf, directories: &[Utf8PathBuf]) -> Vec<Utf8PathBuf> {
    directories
        .iter()
        .map(|directory| {
            if directory.is_absolute() {
                directory.clone()
            } else {
                base.join(directory)
            }
        })
        .collect()
}
