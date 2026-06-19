use anyhow::{Context, Result};
use camino::Utf8PathBuf;
use plater_core::ResolvedPart;

use crate::config::{DefaultsConfig, ResolvedSetConfig, SourceConfig, set_model_transform};
use crate::discover::{discover_inline_manifest, discover_manifest, discover_set};

use super::config::{resolve_directories, resolve_path};

#[derive(Debug)]
pub(super) struct DiscoveredSet {
    pub(super) index: usize,
    pub(super) set: ResolvedSetConfig,
    pub(super) parts: Vec<ResolvedPart>,
}

pub(super) fn discover_one_set(
    index: usize,
    project_dir: &Utf8PathBuf,
    defaults: &DefaultsConfig,
    set: ResolvedSetConfig,
) -> Result<DiscoveredSet> {
    let set_transform = set_model_transform(defaults, &set)?;
    let parts = match &set.source {
        SourceConfig::Directories { directories } => {
            let directories = resolve_directories(project_dir, directories);
            discover_set(&directories, &set.include, &set.exclude, set_transform)
        }
        SourceConfig::Manifest {
            path: Some(path),
            files: None,
        } => {
            let manifest_path = resolve_path(project_dir, path);
            discover_manifest(&manifest_path, project_dir, set_transform)
        }
        SourceConfig::Manifest {
            path: None,
            files: Some(files),
        } => discover_inline_manifest(files, project_dir, set_transform),
        SourceConfig::Manifest { .. } => {
            unreachable!("manifest source validation requires exactly one of path or files")
        }
    }
    .with_context(|| format!("failed to discover set {}", set.name))?;

    Ok(DiscoveredSet { index, set, parts })
}
