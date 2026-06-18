use camino::Utf8PathBuf;
use clap::{Parser, Subcommand};
use clap_complete::Shell;

use crate::config::{Layout, Slicer};
use crate::placement_report::PlacementReportFormat;

/// Top-level subcommands.
#[derive(Debug, Subcommand)]
pub enum Command {
    /// Generate shell completions to stdout.
    Completions {
        /// Shell to generate completions for.
        #[arg(value_enum)]
        shell: Shell,
    },
}

/// Command-line arguments for the `plater-rs` binary.
#[derive(Debug, Parser)]
#[command(name = "plater-rs")]
#[command(about = "Pack directory-based STL batches into 3MF print plates")]
#[command(version)]
pub struct Args {
    /// Optional project TOML file. Defaults to ./plater.toml or ./prints.toml.
    #[arg(value_name = "PROJECT_CONFIG")]
    pub project_config_path: Option<Utf8PathBuf>,

    /// Optional set name to process from the project config.
    #[arg(short = 'S', long = "set")]
    pub selected_set: Option<String>,

    /// Override the merged output directory.
    #[arg(short = 'o', long)]
    pub output_dir: Option<Utf8PathBuf>,

    /// Override the slicer compatibility target for generated 3MF output.
    #[arg(long, value_enum)]
    pub slicer: Option<Slicer>,

    /// Override the generated 3MF output layout.
    #[arg(long, value_enum)]
    pub layout: Option<Layout>,

    /// Resolve config and discovery without loading meshes, packing, or writing output.
    #[arg(short = 'n', long)]
    pub dry_run: bool,

    /// Replace expected output files immediately before writing them.
    #[arg(short = 'f', long)]
    pub overwrite: bool,

    /// Remove plater-rs-recognized outputs for selected sets after packing succeeds.
    #[arg(long)]
    pub clean_output: bool,

    /// Total packing worker threads. Omit to let Rayon choose.
    #[arg(short = 't', long, value_parser = parse_thread_count)]
    pub threads: Option<usize>,

    /// Number of independent sets to pack concurrently.
    #[arg(short = 'j', long, default_value_t = 2, value_parser = parse_concurrency)]
    pub concurrency: usize,

    /// Write a placement report under the output directory, optionally with this filename.
    #[arg(short = 'r', long, value_name = "FILENAME", num_args = 0..=1)]
    pub placement_report: Option<Option<String>>,

    /// Serialization format for `--placement-report`.
    #[arg(long, value_enum)]
    pub placement_report_format: Option<PlacementReportFormat>,

    /// Explicit global config file to merge before the project config.
    #[arg(long = "config")]
    pub global_config: Option<Utf8PathBuf>,

    /// Disable global config loading, including an explicit `--config` path.
    #[arg(long, conflicts_with = "global_config")]
    pub no_global_config: bool,

    /// Suppress progress output on stderr while preserving errors.
    #[arg(short = 'q', long)]
    pub quiet: bool,

    /// Continue processing other sets after per-set failures.
    #[arg(long)]
    pub keep_going: bool,

    #[command(subcommand)]
    pub command: Option<Command>,
}

fn parse_thread_count(input: &str) -> Result<usize, String> {
    parse_positive_count("thread count", input)
}

fn parse_concurrency(input: &str) -> Result<usize, String> {
    parse_positive_count("concurrency", input)
}

fn parse_positive_count(name: &str, input: &str) -> Result<usize, String> {
    let count = input
        .parse::<usize>()
        .map_err(|error| format!("{name} must be a positive integer: {error}"))?;
    if count == 0 {
        return Err(format!("{name} must be at least 1"));
    }
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn threads_default_to_auto_and_concurrency_defaults_to_two() {
        let args = Args::try_parse_from(["plater-rs", "prints.toml"]).unwrap();

        assert_eq!(args.threads, None);
        assert_eq!(args.concurrency, 2);
    }

    #[test]
    fn threads_accept_only_positive_counts() {
        let counted = Args::try_parse_from(["plater-rs", "prints.toml", "--threads", "4"]).unwrap();
        let auto =
            Args::try_parse_from(["plater-rs", "prints.toml", "--threads", "auto"]).unwrap_err();

        assert_eq!(counted.threads, Some(4));
        assert!(auto.to_string().contains("invalid value"));
    }

    #[test]
    fn concurrency_is_a_separate_positive_count() {
        let args =
            Args::try_parse_from(["plater-rs", "prints.toml", "--concurrency", "3"]).unwrap();
        let error =
            Args::try_parse_from(["plater-rs", "prints.toml", "--concurrency", "0"]).unwrap_err();

        assert_eq!(args.concurrency, 3);
        assert!(error.to_string().contains("invalid value"));
    }

    #[test]
    fn project_config_is_optional_and_short_flags_parse() {
        let args = Args::try_parse_from([
            "plater-rs",
            "-n",
            "-q",
            "-f",
            "-S",
            "brackets",
            "-o",
            "out",
            "-t",
            "4",
            "-j",
            "2",
            "-r",
            "placements.csv",
        ])
        .unwrap();

        assert_eq!(args.project_config_path, None);
        assert!(args.dry_run);
        assert!(args.quiet);
        assert!(args.overwrite);
        assert_eq!(args.selected_set.as_deref(), Some("brackets"));
        assert_eq!(
            args.output_dir.as_deref(),
            Some(camino::Utf8Path::new("out"))
        );
        assert_eq!(args.threads, Some(4));
        assert_eq!(args.concurrency, 2);
        assert_eq!(
            args.placement_report,
            Some(Some("placements.csv".to_owned()))
        );
    }

    #[test]
    fn placement_report_accepts_space_form_and_value_less_form() {
        let named = Args::try_parse_from(["plater-rs", "--placement-report", "out.json"]).unwrap();
        let defaulted = Args::try_parse_from(["plater-rs", "--placement-report"]).unwrap();

        assert_eq!(named.placement_report, Some(Some("out.json".to_owned())));
        assert_eq!(defaulted.placement_report, Some(None));
    }

    #[test]
    fn completions_subcommand_parses_without_project_config() {
        let args = Args::try_parse_from(["plater-rs", "completions", "zsh"]).unwrap();

        assert!(matches!(
            args.command,
            Some(Command::Completions {
                shell: clap_complete::Shell::Zsh
            })
        ));
        assert_eq!(args.project_config_path, None);
    }
}
