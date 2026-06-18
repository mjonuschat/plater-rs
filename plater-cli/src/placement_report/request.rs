use std::path::{Component, Path};

use anyhow::{Context, Result, bail};
use camino::Utf8Path;

use super::{PlacementReportFormat, PlacementReportRequest};

/// Resolves optional report CLI args into a concrete report request.
pub fn resolve_report_request(
    output_dir: &Utf8Path,
    placement_report: Option<Option<String>>,
) -> Result<Option<PlacementReportRequest>> {
    let Some(filename) = placement_report else {
        return Ok(None);
    };

    let filename =
        filename.unwrap_or_else(|| PlacementReportFormat::Json.default_filename().to_owned());
    validate_plain_report_filename(&filename)?;
    let format = infer_report_format(&filename)?;

    Ok(Some(PlacementReportRequest {
        path: output_dir.join(filename),
        format,
    }))
}

fn infer_report_format(filename: &str) -> Result<PlacementReportFormat> {
    let lower = filename.to_ascii_lowercase();
    if lower.ends_with(".json") {
        Ok(PlacementReportFormat::Json)
    } else if lower.ends_with(".csv") {
        Ok(PlacementReportFormat::Csv)
    } else {
        bail!("placement report filename must end in .json or .csv: {filename}");
    }
}

/// Checks report path collisions before expensive work starts.
pub fn preflight_report_output(
    request: Option<&PlacementReportRequest>,
    output_dir: &Utf8Path,
    overwrite: bool,
) -> Result<()> {
    let Some(request) = request else {
        return Ok(());
    };

    if !request.path.exists() {
        return Ok(());
    }

    if request.path.is_dir() {
        bail!(
            "placement report path exists as a directory: {}",
            request.path
        );
    }

    if !overwrite {
        bail!("placement report path already exists: {}", request.path);
    }

    verify_report_target_under_output_dir(output_dir, &request.path)?;

    Ok(())
}

fn validate_plain_report_filename(filename: &str) -> Result<()> {
    if filename.is_empty() || filename.contains('/') || filename.contains('\\') {
        bail!("placement report filename must be a plain filename: {filename}");
    }

    let mut components = Path::new(filename).components();
    match (components.next(), components.next()) {
        (Some(Component::Normal(_)), None) => Ok(()),
        _ => bail!("placement report filename must be a plain filename: {filename}"),
    }
}

fn verify_report_target_under_output_dir(output_dir: &Utf8Path, path: &Utf8Path) -> Result<()> {
    let root = std::fs::canonicalize(output_dir)
        .with_context(|| format!("failed to canonicalize output directory: {output_dir}"))?;
    let target = std::fs::canonicalize(path)
        .with_context(|| format!("failed to canonicalize placement report path: {path}"))?;
    if target == root || !target.starts_with(&root) {
        bail!("placement report path is outside output directory: {path}");
    }
    Ok(())
}
