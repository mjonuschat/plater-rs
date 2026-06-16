//! Core packing pipeline for plater-rs.

mod diagnostics;
mod input;
mod model;

pub use diagnostics::{PackError, PackWarning};
pub use input::load_stl_mesh;
pub use model::{
    BedSize, Footprint, Mesh, PackRequest, PackResult, PackablePart, PartSource, Placement,
    PlacementRotationStep, Plate, Point3, PrinterProfile, ResolvedPart, Triangle,
};

/// Returns the crate version compiled into this build.
pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}
