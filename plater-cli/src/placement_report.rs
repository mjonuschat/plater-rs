use std::path::{Component, Path};

use anyhow::{Result, bail};
use camino::{Utf8Path, Utf8PathBuf};
use clap::ValueEnum;

/// Placement report serialization format.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum PlacementReportFormat {
    /// Nested JSON report.
    #[value(name = "json")]
    Json,
    /// Flat one-row-per-instance CSV report.
    #[value(name = "csv")]
    Csv,
}

impl PlacementReportFormat {
    /// Default filename used when `--placement-report` has no value.
    pub fn default_filename(self) -> &'static str {
        match self {
            Self::Json => "report.json",
            Self::Csv => "report.csv",
        }
    }
}

/// Resolved report output request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlacementReportRequest {
    /// Report path under the output directory.
    pub path: Utf8PathBuf,
    /// Requested report format.
    pub format: PlacementReportFormat,
}

/// Resolves optional report CLI args into a concrete report request.
pub fn resolve_report_request(
    output_dir: &Utf8Path,
    placement_report: Option<Option<String>>,
    format: Option<PlacementReportFormat>,
) -> Result<Option<PlacementReportRequest>> {
    let Some(filename) = placement_report else {
        if format.is_some() {
            bail!("--placement-report-format requires --placement-report");
        }
        return Ok(None);
    };

    let format = format.unwrap_or(PlacementReportFormat::Json);
    let filename = filename.unwrap_or_else(|| format.default_filename().to_owned());
    validate_plain_report_filename(&filename)?;

    Ok(Some(PlacementReportRequest {
        path: output_dir.join(filename),
        format,
    }))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn report_request_uses_default_filename_from_format() {
        let output = Utf8Path::new("output");

        let request = resolve_report_request(output, Some(None), Some(PlacementReportFormat::Csv))
            .unwrap()
            .unwrap();

        assert_eq!(request.path, Utf8PathBuf::from("output/report.csv"));
        assert_eq!(request.format, PlacementReportFormat::Csv);
    }

    #[test]
    fn explicit_report_filename_is_literal_and_format_wins() {
        let output = Utf8Path::new("output");

        let request = resolve_report_request(
            output,
            Some(Some("custom.json".to_owned())),
            Some(PlacementReportFormat::Csv),
        )
        .unwrap()
        .unwrap();

        assert_eq!(request.path, Utf8PathBuf::from("output/custom.json"));
        assert_eq!(request.format, PlacementReportFormat::Csv);
    }

    #[test]
    fn report_format_without_report_is_rejected() {
        let error = resolve_report_request(
            Utf8Path::new("output"),
            None,
            Some(PlacementReportFormat::Csv),
        )
        .unwrap_err();

        assert!(error.to_string().contains("requires --placement-report"));
    }

    #[test]
    fn path_like_report_filenames_are_rejected() {
        for filename in ["", ".", "..", "../x.json", "nested/x.json", "x.json/"] {
            let error = resolve_report_request(
                Utf8Path::new("output"),
                Some(Some(filename.to_owned())),
                None,
            )
            .unwrap_err();

            assert!(
                error.to_string().contains("plain filename"),
                "expected plain filename error for {filename:?}; got {error:#}"
            );
        }
    }
}
