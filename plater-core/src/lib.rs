//! Core packing pipeline for plater-rs.

mod diagnostics;
mod model;

pub use diagnostics::{PackError, PackWarning};
pub use model::{BedSize, PartSource, PlacementRotationStep, PrinterProfile, ResolvedPart};

/// Returns the crate version compiled into this build.
pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}
