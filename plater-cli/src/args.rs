use camino::Utf8PathBuf;
use clap::{Parser, ValueEnum};

/// Output layout selected for generated 3MF files.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum OutputMode {
    /// Write one PrusaSlicer multi-bed 3MF project per set.
    MultiBed,
    /// Write one compatibility 3MF file per physical plate.
    PerPlate,
}

/// Command-line arguments for the `plater-rs` binary.
#[derive(Debug, Parser)]
#[command(name = "plater-rs")]
#[command(about = "Pack directory-based STL batches into 3MF print plates")]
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

    /// Select generated 3MF output layout.
    #[arg(long, value_enum, default_value_t = OutputMode::PerPlate)]
    pub output_mode: OutputMode,

    /// Resolve config and discovery without loading meshes, packing, or writing output.
    #[arg(long)]
    pub dry_run: bool,

    /// Explicit global config file to merge before the project config.
    #[arg(long = "config")]
    pub global_config: Option<Utf8PathBuf>,

    /// Disable global config loading, including an explicit `--config` path.
    #[arg(long, conflicts_with = "global_config")]
    pub no_global_config: bool,
}
