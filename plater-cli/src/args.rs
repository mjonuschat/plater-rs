use camino::Utf8PathBuf;
use clap::Parser;

use crate::config::{Layout, Slicer};

/// Command-line arguments for the `plater-rs` binary.
#[derive(Debug, Parser)]
#[command(name = "plater-rs")]
#[command(about = "Pack directory-based STL batches into 3MF print plates")]
#[command(version)]
pub struct Args {
    /// Project TOML file describing printers and directory-based part sets.
    #[arg(value_name = "PROJECT_CONFIG")]
    pub project_config_path: Utf8PathBuf,

    /// Optional set name to process from the project config.
    #[arg(long = "set")]
    pub selected_set: Option<String>,

    /// Override the merged output directory.
    #[arg(long)]
    pub output_dir: Option<Utf8PathBuf>,

    /// Override the slicer compatibility target for generated 3MF output.
    #[arg(long, value_enum)]
    pub slicer: Option<Slicer>,

    /// Override the generated 3MF output layout.
    #[arg(long, value_enum)]
    pub layout: Option<Layout>,

    /// Resolve config and discovery without loading meshes, packing, or writing output.
    #[arg(long)]
    pub dry_run: bool,

    /// Replace expected output files immediately before writing them.
    #[arg(long)]
    pub overwrite: bool,

    /// Remove plater-rs-recognized outputs for selected sets after packing succeeds.
    #[arg(long)]
    pub clean_output: bool,

    /// Explicit global config file to merge before the project config.
    #[arg(long = "config")]
    pub global_config: Option<Utf8PathBuf>,

    /// Disable global config loading, including an explicit `--config` path.
    #[arg(long, conflicts_with = "global_config")]
    pub no_global_config: bool,
}
