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
    default_transform: ModelTransform,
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
    for path in paths {
        let file_name = path.file_name().unwrap_or_default().to_owned();
        let parsed = parse_part_filename(&file_name, default_transform)?;
        discovered.push((path, parsed));
    }

    Ok(build_resolved_parts(discovered))
}

/// Discovers STL parts from a line-based manifest in explicit manifest order.
pub fn discover_manifest(
    manifest_path: &Utf8Path,
    entry_base_dir: &Utf8Path,
    default_transform: ModelTransform,
) -> Result<Vec<ResolvedPart>> {
    let manifest_path = canonicalize_file(manifest_path)
        .with_context(|| format!("manifest file is missing or unreadable: {manifest_path}"))?;
    let text = fs::read_to_string(&manifest_path)
        .with_context(|| format!("manifest file is not valid UTF-8: {manifest_path}"))?;

    discover_manifest_entries(
        text.lines(),
        entry_base_dir,
        default_transform,
        ManifestEntryKind::External,
        format!("manifest resolves to no STL files: {manifest_path}"),
    )
}

/// Discovers STL parts from inline manifest entries in explicit manifest order.
pub fn discover_inline_manifest(
    files: &[String],
    entry_base_dir: &Utf8Path,
    default_transform: ModelTransform,
) -> Result<Vec<ResolvedPart>> {
    discover_manifest_entries(
        files.iter().map(String::as_str),
        entry_base_dir,
        default_transform,
        ManifestEntryKind::Inline,
        "inline manifest resolves to no STL files".to_owned(),
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ManifestEntryKind {
    External,
    Inline,
}

impl ManifestEntryKind {
    fn label(self, entry_number: usize) -> String {
        match self {
            Self::External => format!("manifest line {entry_number}"),
            Self::Inline => format!("inline manifest entry {entry_number}"),
        }
    }
}

fn discover_manifest_entries<'a, I>(
    entries: I,
    entry_base_dir: &Utf8Path,
    default_transform: ModelTransform,
    entry_kind: ManifestEntryKind,
    empty_message: String,
) -> Result<Vec<ResolvedPart>>
where
    I: IntoIterator<Item = &'a str>,
{
    let mut discovered = Vec::new();
    for (entry_index, raw_entry) in entries.into_iter().enumerate() {
        let entry_number = entry_index + 1;
        let entry_label = entry_kind.label(entry_number);
        if entry_kind == ManifestEntryKind::Inline
            && (raw_entry.contains('\n') || raw_entry.contains('\r'))
        {
            bail!("{entry_label} contains an embedded newline");
        }
        let trimmed = raw_entry.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }

        let (entry_text, line_quantity) = split_manifest_quantity(trimmed)
            .with_context(|| format!("invalid manifest quantity on {entry_label}"))?;
        let entry_path = entry_base_dir.join(entry_text);
        let path = canonicalize_manifest_entry(&entry_path, &entry_label)?;
        if !is_stl_path(path.as_std_path()) {
            bail!("{entry_label} is not an STL file: {path}");
        }

        let file_name = path.file_name().unwrap_or_default().to_owned();
        let mut parsed = parse_part_filename(&file_name, default_transform)
            .with_context(|| format!("invalid filename directives on {entry_label}"))?;
        if let Some(quantity) = line_quantity {
            if parsed.has_quantity_directive {
                bail!("{entry_label} combines a line quantity with filename quantity: {file_name}");
            }
            parsed.quantity = quantity;
        }
        discovered.push((path, parsed));
    }

    if discovered.is_empty() {
        bail!("{empty_message}");
    }

    Ok(build_resolved_parts(discovered))
}

fn build_resolved_parts(discovered: Vec<(Utf8PathBuf, ParsedPartFilename)>) -> Vec<ResolvedPart> {
    let reserved_names = discovered
        .iter()
        .map(|(_, parsed)| parsed.display_base.clone())
        .collect::<BTreeSet<_>>();
    let mut base_counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut used_names: BTreeSet<String> = BTreeSet::new();
    let mut parts = Vec::new();

    for (path, parsed) in discovered {
        let base = parsed.display_base;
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
            quantity: parsed.quantity,
            transform: parsed.transform,
        });
    }

    parts
}

/// Filename metadata parsed from terminal plater-rs directives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedPartFilename {
    /// Display-name base before duplicate suffixing.
    pub display_base: String,
    /// Number of instances requested for this STL.
    pub quantity: usize,
    /// Whether the filename itself contained a terminal `_xN` quantity directive.
    pub has_quantity_directive: bool,
    /// Model transform resolved from set defaults and filename overrides.
    pub transform: ModelTransform,
}

/// Parses the lowercase `_xN` quantity directive from a filename.
///
/// Files without a terminal `_xN` suffix have quantity `1`. `_x0`, terminal `_x`, duplicate
/// quantity directives, integer overflow, and values above [`MAX_QUANTITY`] are rejected.
pub fn parse_quantity_directive(file_name: &str) -> Result<usize> {
    Ok(parse_part_filename(file_name, ModelTransform::default())?.quantity)
}

/// Parses terminal plater-rs filename directives.
///
/// Directives are lowercase terminal underscore tokens only: `_xN` for quantity, `_rN` for
/// baked model-Z rotation degrees, and `_sN` for uniform percent scale. The suffix tokens are
/// composable in any order, each axis may appear once, and middle `_x`/`_r`/`_s` text is part of
/// the display base.
pub fn parse_part_filename(
    file_name: &str,
    default_transform: ModelTransform,
) -> Result<ParsedPartFilename> {
    let stem = Utf8Path::new(file_name).file_stem().unwrap_or(file_name);
    let mut tokens: Vec<&str> = stem.split('_').collect();
    let mut quantity = 1;
    let mut model_rotation_degrees = default_transform.model_rotation_degrees;
    let mut scale_percent = default_transform.scale_percent;
    let mut seen_quantity = false;
    let mut seen_rotation = false;
    let mut seen_scale = false;

    while tokens.len() > 1 {
        let token = tokens.last().copied().unwrap_or_default();
        let Some(kind) = directive_kind(token) else {
            break;
        };
        let digits = &token[1..];
        if digits.is_empty() {
            bail!(
                "{} directive has no decimal digits: {file_name}",
                directive_name(kind)
            );
        }

        match kind {
            DirectiveKind::Quantity => {
                if seen_quantity {
                    bail!("duplicate quantity directive: {file_name}");
                }
                seen_quantity = true;
                quantity = parse_quantity_value(digits, file_name)?;
            }
            DirectiveKind::Rotation => {
                if seen_rotation {
                    bail!("duplicate rotation directive: {file_name}");
                }
                seen_rotation = true;
                let degrees = digits
                    .parse::<u64>()
                    .with_context(|| format!("rotation directive is too large: {file_name}"))?;
                model_rotation_degrees = crate::config::normalize_model_rotation_degrees(degrees)?;
            }
            DirectiveKind::Scale => {
                if seen_scale {
                    bail!("duplicate scale directive: {file_name}");
                }
                seen_scale = true;
                let scale = digits
                    .parse::<u64>()
                    .with_context(|| format!("scale directive is too large: {file_name}"))?;
                scale_percent = crate::config::validate_scale_percent(scale)?;
            }
        }

        tokens.pop();
    }

    Ok(ParsedPartFilename {
        display_base: tokens.join("_"),
        quantity,
        has_quantity_directive: seen_quantity,
        transform: ModelTransform {
            model_rotation_degrees,
            scale_percent,
        },
    })
}

#[derive(Debug, Clone, Copy)]
enum DirectiveKind {
    Quantity,
    Rotation,
    Scale,
}

fn directive_kind(token: &str) -> Option<DirectiveKind> {
    let bytes = token.as_bytes();
    let (&marker, digits) = bytes.split_first()?;
    let kind = match marker {
        b'x' => DirectiveKind::Quantity,
        b'r' => DirectiveKind::Rotation,
        b's' => DirectiveKind::Scale,
        _ => return None,
    };
    if digits.iter().all(u8::is_ascii_digit) {
        Some(kind)
    } else {
        None
    }
}

fn directive_name(kind: DirectiveKind) -> &'static str {
    match kind {
        DirectiveKind::Quantity => "quantity",
        DirectiveKind::Rotation => "rotation",
        DirectiveKind::Scale => "scale",
    }
}

fn parse_quantity_value(value: &str, file_name: &str) -> Result<usize> {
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

fn split_manifest_quantity(line: &str) -> Result<(&str, Option<usize>)> {
    let trimmed = line.trim_end();
    let Some(index) = trimmed.rfind(char::is_whitespace) else {
        return Ok((trimmed, None));
    };
    let (path_text, tail) = trimmed.split_at(index);
    let tail = tail.trim();
    if tail.chars().all(|character| character.is_ascii_digit()) {
        let path_text = path_text.trim_end();
        if path_text.is_empty() {
            bail!("manifest entry path is empty");
        }
        let quantity = parse_quantity_value(tail, line)?;
        Ok((path_text, Some(quantity)))
    } else {
        Ok((trimmed, None))
    }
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

fn canonicalize_file(path: &Utf8Path) -> Result<Utf8PathBuf> {
    let path =
        fs::canonicalize(path).with_context(|| format!("file is missing or unreadable: {path}"))?;
    if !path.is_file() {
        bail!("file is missing or unreadable: {}", path.display());
    }
    Utf8PathBuf::from_path_buf(path)
        .map_err(|path| anyhow!("file path is not valid UTF-8: {}", path.display()))
}

fn canonicalize_manifest_entry(path: &Utf8Path, entry_label: &str) -> Result<Utf8PathBuf> {
    let path =
        fs::canonicalize(path).with_context(|| format!("{entry_label} path is missing: {path}"))?;
    if !path.is_file() {
        bail!("{entry_label} path is not a file: {}", path.display());
    }
    Utf8PathBuf::from_path_buf(path)
        .map_err(|path| anyhow!("{entry_label} path is not valid UTF-8: {}", path.display()))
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
