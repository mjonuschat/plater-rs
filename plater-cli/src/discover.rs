use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use anyhow::{Context, Result, anyhow, bail};
use camino::{Utf8Path, Utf8PathBuf};
use plater_core::{ModelTransform, PartSource, ResolvedPart};
use walkdir::{DirEntry, WalkDir};

/// Maximum per-file quantity accepted by v0.1 discovery before instance expansion.
pub const MAX_QUANTITY: usize = 10_000;

/// Discovers STL parts from configured directories in deterministic canonical path order.
///
/// Hidden files and directories below each configured root are ignored, but a configured root
/// itself is honored even if its name starts with `.`. Include and exclude filters are substring
/// matches on UTF-8 filenames, with excludes winning. Matching STL paths must be valid UTF-8;
/// non-UTF-8 non-STL paths are ignored before conversion.
pub fn discover_set(
    directories: &[Utf8PathBuf],
    include: &[String],
    exclude: &[String],
) -> Result<Vec<ResolvedPart>> {
    let mut paths = BTreeSet::new();

    for directory in directories {
        let directory = canonicalize_directory(directory)?;

        for entry in WalkDir::new(&directory)
            .into_iter()
            .filter_entry(|entry| !is_hidden(entry))
        {
            let entry =
                entry.with_context(|| format!("source directory is unreadable: {directory}"))?;
            if !entry.file_type().is_file() {
                continue;
            }

            if is_stl_path(entry.path()) && passes_filters(entry.path(), include, exclude) {
                let path = fs::canonicalize(entry.path()).with_context(|| {
                    format!("source path is unreadable: {}", entry.path().display())
                })?;
                let path = Utf8PathBuf::from_path_buf(path).map_err(|path| {
                    anyhow!("selected STL path is not valid UTF-8: {}", path.display())
                })?;
                paths.insert(path);
            }
        }
    }

    if paths.is_empty() {
        bail!("set resolves to no STL files");
    }

    let mut discovered = Vec::new();
    let mut reserved_names = BTreeSet::new();
    for path in paths {
        let file_name = path.file_name().unwrap_or_default().to_owned();
        let quantity = parse_quantity_directive(&file_name)?;
        let base = display_base_name(&path);
        reserved_names.insert(base.clone());
        discovered.push((path, quantity, base));
    }

    let mut base_counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut used_names: BTreeSet<String> = BTreeSet::new();
    let mut parts = Vec::new();

    for (path, quantity, base) in discovered {
        let count = base_counts.entry(base.clone()).or_insert(0);
        let display_name = loop {
            *count += 1;
            let candidate = if *count == 1 {
                base.clone()
            } else {
                format!("{base}_{count}")
            };
            if !used_names.contains(&candidate)
                && (*count == 1 || !reserved_names.contains(&candidate))
            {
                break candidate;
            }
        };
        used_names.insert(display_name.clone());

        parts.push(ResolvedPart {
            display_name,
            source: PartSource::Path(path),
            quantity,
            transform: ModelTransform::default(),
        });
    }

    Ok(parts)
}

/// Parses the lowercase `_xN` quantity directive from a filename.
///
/// Files without a terminal `_xN` suffix have quantity `1`. `_x0`, terminal `_x`, multiple
/// numeric directives, integer overflow, and values above [`MAX_QUANTITY`] are rejected.
pub fn parse_quantity_directive(file_name: &str) -> Result<usize> {
    let stem = Utf8Path::new(file_name).file_stem().unwrap_or(file_name);
    let occurrences = quantity_occurrences(stem);
    let terminal = occurrences
        .iter()
        .find(|occurrence| occurrence.digits_end == stem.len());

    let Some(terminal) = terminal else {
        if stem.ends_with("_x") {
            bail!("quantity directive has no decimal digits: {file_name}");
        }
        return Ok(1);
    };

    if occurrences.len() > 1 {
        bail!("file contains multiple _xN quantity directives: {file_name}");
    }
    if terminal.digits_start == terminal.digits_end {
        bail!("quantity directive has no decimal digits: {file_name}");
    }

    let value = &stem[terminal.digits_start..terminal.digits_end];
    let quantity = value
        .parse::<usize>()
        .with_context(|| format!("quantity directive is too large: {file_name}"))?;
    if quantity == 0 {
        bail!("quantity directive must be greater than zero: {file_name}");
    }
    if quantity > MAX_QUANTITY {
        bail!("quantity directive exceeds maximum {MAX_QUANTITY}: {file_name}");
    }

    Ok(quantity)
}

#[derive(Debug, Clone, Copy)]
struct QuantityOccurrence {
    marker_start: usize,
    digits_start: usize,
    digits_end: usize,
}

fn quantity_occurrences(stem: &str) -> Vec<QuantityOccurrence> {
    let bytes = stem.as_bytes();
    let mut occurrences = Vec::new();

    for index in 0..bytes.len().saturating_sub(1) {
        if bytes[index] == b'_' && bytes[index + 1] == b'x' {
            let start = index + 2;
            let mut end = start;
            while end < bytes.len() && bytes[end].is_ascii_digit() {
                end += 1;
            }
            if end > start {
                occurrences.push(QuantityOccurrence {
                    marker_start: index,
                    digits_start: start,
                    digits_end: end,
                });
            }
        }
    }

    occurrences
}

fn canonicalize_directory(directory: &Utf8Path) -> Result<Utf8PathBuf> {
    let path = fs::canonicalize(directory)
        .with_context(|| format!("source directory is missing or unreadable: {directory}"))?;
    if !path.is_dir() {
        bail!("source directory is missing or unreadable: {directory}");
    }
    Utf8PathBuf::from_path_buf(path).map_err(|path| {
        anyhow!(
            "source directory path is not valid UTF-8: {}",
            path.display()
        )
    })
}

fn is_hidden(entry: &DirEntry) -> bool {
    entry.depth() > 0 && entry.file_name().to_string_lossy().starts_with('.')
}

fn is_stl_path(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .map(|extension| extension.eq_ignore_ascii_case("stl"))
        .unwrap_or(false)
}

fn passes_filters(path: &Path, include: &[String], exclude: &[String]) -> bool {
    let Some(file_name) = path.file_name().and_then(|name| name.to_str()) else {
        return include.is_empty() && exclude.is_empty();
    };
    let included = include.is_empty() || include.iter().any(|needle| file_name.contains(needle));
    let excluded = exclude.iter().any(|needle| file_name.contains(needle));
    included && !excluded
}

fn display_base_name(path: &Utf8Path) -> String {
    strip_quantity(path.file_stem().unwrap_or_default()).to_owned()
}

fn strip_quantity(stem: &str) -> &str {
    let occurrences = quantity_occurrences(stem);
    if occurrences.len() == 1 && occurrences[0].digits_end == stem.len() {
        &stem[..occurrences[0].marker_start]
    } else {
        stem
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    #[cfg(unix)]
    use std::ffi::OsString;
    #[cfg(unix)]
    use std::os::unix::ffi::OsStringExt;

    #[cfg(unix)]
    #[test]
    fn non_utf8_non_stl_path_is_not_stl_candidate() {
        let path = PathBuf::from(OsString::from_vec(b"not-utf8-\xFF.txt".to_vec()));

        assert!(!super::is_stl_path(&path));
    }
}
