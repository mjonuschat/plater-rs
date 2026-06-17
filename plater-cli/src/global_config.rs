use std::fs;

use anyhow::{Context, Result};
use camino::Utf8PathBuf;
use directories::{BaseDirs, ProjectDirs};

use crate::config::{ProjectConfig, load_project_config};

/// User selection for global config loading.
#[derive(Debug, Clone, PartialEq)]
pub enum GlobalConfigRequest {
    /// Do not load global config.
    Disabled,
    /// Load exactly this path.
    Explicit(Utf8PathBuf),
    /// Try default platform candidates and ignore missing files.
    Auto,
}

/// Injectable config search directories for deterministic tests.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigSearchDirs {
    /// Candidate config files in priority order.
    pub candidates: Vec<Utf8PathBuf>,
}

/// Builds the default global config search list for this platform.
pub fn system_config_search_dirs() -> ConfigSearchDirs {
    let mut candidates = Vec::new();

    if let Some(project_dirs) = ProjectDirs::from("", "", "plater-rs")
        && let Ok(path) = Utf8PathBuf::from_path_buf(project_dirs.config_dir().join("config.toml"))
    {
        candidates.push(path);
    }

    if let Some(base_dirs) = BaseDirs::new()
        && let Ok(path) =
            Utf8PathBuf::from_path_buf(base_dirs.home_dir().join(".config/plater-rs/config.toml"))
        && !candidates.contains(&path)
    {
        candidates.push(path);
    }

    ConfigSearchDirs { candidates }
}

/// Loads the selected global config according to CLI flags and default discovery.
pub fn load_global_config(
    request: GlobalConfigRequest,
    search_dirs: &ConfigSearchDirs,
) -> Result<Option<ProjectConfig>> {
    match request {
        GlobalConfigRequest::Disabled => Ok(None),
        GlobalConfigRequest::Explicit(path) => {
            let text = fs::read_to_string(&path)
                .with_context(|| format!("global config file cannot be read: {path}"))?;
            Ok(Some(
                load_project_config(&text).context("global config TOML could not be parsed")?,
            ))
        }
        GlobalConfigRequest::Auto => {
            for path in &search_dirs.candidates {
                if path.exists() {
                    let text = fs::read_to_string(path)
                        .with_context(|| format!("global config file cannot be read: {path}"))?;
                    return Ok(Some(
                        load_project_config(&text)
                            .context("global config TOML could not be parsed")?,
                    ));
                }
            }
            Ok(None)
        }
    }
}
