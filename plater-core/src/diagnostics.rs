use camino::Utf8PathBuf;
use thiserror::Error;

/// Non-fatal diagnostics produced while resolving or packing a request.
#[derive(Debug, Clone, PartialEq)]
pub enum PackWarning {
    /// A part produced more than one disconnected XY footprint island.
    MultiIslandFootprint { part: String },
    /// Centering was skipped because a keep-out zone blocks the centered target.
    CenteringSkipped { plate: usize },
    /// Packing produced enough plates to deserve explicit user attention.
    HighPlateCount { plates: usize },
    /// A plate's occupied area is low relative to its printable area.
    PoorUtilization { plate: usize, utilization: f64 },
    /// Optional output metadata could not be represented exactly.
    OutputMetadataFallback { detail: String },
}

/// Fatal errors produced by reusable packing code.
#[derive(Debug, Error)]
pub enum PackError {
    /// Printer bed constraints are invalid.
    #[error("invalid printer constraints for {printer}: {message}")]
    InvalidPrinterConstraints { printer: String, message: String },
    /// An STL file could not be parsed or read as mesh data.
    #[error("STL file cannot be loaded: {path}: {message}")]
    StlLoad { path: Utf8PathBuf, message: String },
    /// An STL parsed successfully but contained no usable triangles.
    #[error("STL file has no usable mesh data: {path}")]
    EmptyMesh { path: Utf8PathBuf },
    /// Footprint extraction dropped all projected geometry for a part.
    #[error("footprint extraction produced no valid polygon for {part}")]
    EmptyFootprint { part: String },
    /// A part cannot fit on an empty printer bed in any allowed orientation.
    #[error("part does not fit on printer bed: {part}")]
    PartDoesNotFit { part: String },
    /// A requested model preprocessing transform produced invalid geometry.
    #[error("model transform is invalid for {part}: {message}")]
    InvalidTransform { part: String, message: String },
    /// A placement was committed but could not be indexed for later collision checks.
    #[error("internal packing invariant failed: {message}")]
    InternalPackingInvariant { message: String },
    /// Output writing was stopped because the target path already exists.
    #[error("output path already exists: {path}")]
    OutputExists { path: Utf8PathBuf },
    /// Output writing failed after the target path was selected.
    #[error("3MF output failed for {path}: {message}")]
    OutputWrite { path: Utf8PathBuf, message: String },
}
