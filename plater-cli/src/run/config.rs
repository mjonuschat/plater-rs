use std::fs;

use anyhow::{Context, Result, bail};
use camino::{Utf8Path, Utf8PathBuf};

use crate::args::Args;
use crate::config::{CliOverrides, ResolvedConfig, load_project_config, merge_configs};
use crate::global_config::{GlobalConfigRequest, load_global_config, system_config_search_dirs};

pub(super) fn resolve_config(args: &Args) -> Result<(Utf8PathBuf, ResolvedConfig)> {
    let project_config_path = resolve_project_config_path(args.project_config_path.clone())?;
    let project_text = read_to_string(&project_config_path)?;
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

    Ok((project_config_path, merged))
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

fn read_to_string(path: &Utf8Path) -> Result<String> {
    fs::read_to_string(path).with_context(|| format!("config file cannot be read: {path}"))
}

pub(super) fn resolve_directories(
    base: &Utf8Path,
    directories: &[Utf8PathBuf],
) -> Vec<Utf8PathBuf> {
    directories
        .iter()
        .map(|directory| resolve_path(base, directory))
        .collect()
}

pub(super) fn resolve_path(base: &Utf8Path, path: &Utf8Path) -> Utf8PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        base.join(path)
    }
}
