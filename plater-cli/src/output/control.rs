use std::{env, fs, path::PathBuf};

use anyhow::{Context, Result, bail};
use camino::{Utf8Path, Utf8PathBuf};
use directories::BaseDirs;

use crate::output::paths;

/// Output replacement behavior selected by CLI flags.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct OutputReplacement {
    /// Replace exact output files before writing.
    pub overwrite: bool,
    /// Remove recognized output files for selected sets before writing.
    pub clean_output: bool,
}

/// One selected set's output identity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputSet {
    /// Resolved printer name.
    pub printer: String,
    /// Resolved set name.
    pub set: String,
}

/// Cleans plater-rs-recognized outputs for selected sets.
pub fn clean_outputs(
    output_dir: &Utf8Path,
    project_dir: &Utf8Path,
    sets: &[OutputSet],
) -> Result<()> {
    let Some(root) = canonical_output_root_if_existing(output_dir)? else {
        return Ok(());
    };
    guard_cleanup_root(&root, project_dir)?;

    for set in sets {
        clean_set_outputs(output_dir, &root, set)?;
    }

    Ok(())
}

/// Removes an expected file for `--overwrite`.
pub fn remove_for_overwrite(output_dir: &Utf8Path, path: &Utf8Path) -> Result<()> {
    if !path.exists() {
        return Ok(());
    }
    if path.is_dir() {
        bail!("output path exists as a directory: {path}");
    }
    let root = canonical_output_root_if_existing(output_dir)?
        .with_context(|| format!("output directory is missing: {output_dir}"))?;
    let target = canonicalize_utf8(path)?;
    ensure_strictly_under(&target, &root)?;
    fs::remove_file(path).with_context(|| format!("failed to remove existing output: {path}"))
}

fn clean_set_outputs(output_dir: &Utf8Path, root: &Utf8Path, set: &OutputSet) -> Result<()> {
    let multi_file = paths::multi_bed_file(output_dir, &set.printer, &set.set);
    if multi_file.exists() {
        if multi_file.is_dir() {
            bail!("recognized multi-bed output is a directory: {multi_file}");
        }
        let target = canonicalize_utf8(&multi_file)?;
        ensure_strictly_under(&target, root)?;
        fs::remove_file(&multi_file)
            .with_context(|| format!("failed to remove recognized output: {multi_file}"))?;
    }

    let plate_dir = paths::per_plate_dir(output_dir, &set.printer, &set.set);
    if plate_dir.exists() {
        if !plate_dir.is_dir() {
            bail!("recognized per-plate output path is not a directory: {plate_dir}");
        }
        let canonical_dir = canonicalize_utf8(&plate_dir)?;
        ensure_strictly_under(&canonical_dir, root)?;
        for entry in fs::read_dir(&plate_dir)
            .with_context(|| format!("failed to read output directory: {plate_dir}"))?
        {
            let entry = entry?;
            let path = Utf8PathBuf::from_path_buf(entry.path()).map_err(|path| {
                anyhow::anyhow!("output path is not valid UTF-8: {}", path.display())
            })?;
            if is_plate_output_file(&path) {
                let target = canonicalize_utf8(&path)?;
                ensure_strictly_under(&target, root)?;
                fs::remove_file(&path)
                    .with_context(|| format!("failed to remove recognized output: {path}"))?;
            }
        }
        remove_dir_if_empty(&plate_dir)?;
    }

    Ok(())
}

fn is_plate_output_file(path: &Utf8Path) -> bool {
    let Some(file_name) = path.file_name() else {
        return false;
    };
    file_name.starts_with("plate_") && file_name.ends_with(".3mf")
}

fn remove_dir_if_empty(path: &Utf8Path) -> Result<()> {
    if fs::read_dir(path)
        .with_context(|| format!("failed to inspect output directory: {path}"))?
        .next()
        .is_none()
    {
        fs::remove_dir(path)
            .with_context(|| format!("failed to remove empty output directory: {path}"))?;
    }
    Ok(())
}

fn canonical_output_root_if_existing(output_dir: &Utf8Path) -> Result<Option<Utf8PathBuf>> {
    if !output_dir.exists() {
        return Ok(None);
    }
    if !output_dir.is_dir() {
        bail!("output directory is not a directory: {output_dir}");
    }
    Ok(Some(canonicalize_utf8(output_dir)?))
}

fn canonicalize_utf8(path: &Utf8Path) -> Result<Utf8PathBuf> {
    let canonical = fs::canonicalize(path)
        .with_context(|| format!("failed to canonicalize output path: {path}"))?;
    Utf8PathBuf::from_path_buf(canonical)
        .map_err(|path| anyhow::anyhow!("output path is not valid UTF-8: {}", path.display()))
}

fn guard_cleanup_root(root: &Utf8Path, project_dir: &Utf8Path) -> Result<()> {
    if root.parent().is_none() {
        bail!("refusing to clean filesystem root: {root}");
    }

    let cwd = Utf8PathBuf::from_path_buf(env::current_dir()?).map_err(|path| {
        anyhow::anyhow!("current directory is not valid UTF-8: {}", path.display())
    })?;
    reject_root_or_ancestor(root, &cwd, "current working directory")?;

    let project_dir = canonicalize_utf8(project_dir)?;
    reject_root_or_ancestor(root, &project_dir, "project config directory")?;

    if let Some(base_dirs) = BaseDirs::new() {
        let home =
            Utf8PathBuf::from_path_buf(PathBuf::from(base_dirs.home_dir())).map_err(|path| {
                anyhow::anyhow!("home directory is not valid UTF-8: {}", path.display())
            })?;
        reject_root_or_ancestor(root, &home, "home directory")?;
    }

    Ok(())
}

fn reject_root_or_ancestor(root: &Utf8Path, protected: &Utf8Path, label: &str) -> Result<()> {
    if protected == root || protected.starts_with(root) {
        bail!("refusing to clean output directory because it is {label} or its ancestor: {root}");
    }
    Ok(())
}

fn ensure_strictly_under(target: &Utf8Path, root: &Utf8Path) -> Result<()> {
    if target == root || !target.starts_with(root) {
        bail!("refusing to delete output outside output directory: {target}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    use tempfile::tempdir;

    #[test]
    fn clean_outputs_refuses_traversal_even_if_called_with_unsanitized_names() {
        let temp = tempdir().unwrap();
        let root = Utf8PathBuf::from_path_buf(temp.path().to_path_buf()).unwrap();
        let output = root.join("output");
        fs::create_dir_all(&output).unwrap();
        let outside = root.join("outside.3mf");
        fs::write(&outside, b"outside").unwrap();

        let error = clean_outputs(
            &output,
            &root,
            &[OutputSet {
                printer: "..".to_owned(),
                set: "outside".to_owned(),
            }],
        )
        .unwrap_err();

        assert!(error.to_string().contains("outside output directory"));
        assert_eq!(fs::read(outside).unwrap(), b"outside");
    }
}
