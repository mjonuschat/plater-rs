//! Core packing pipeline for plater-rs.

mod diagnostics;
mod footprint;
mod input;
mod model;
mod nest;

pub use diagnostics::{PackError, PackWarning};
pub use footprint::{
    CANDIDATE_QUANTIZATION_STEP, FootprintResult, GEOMETRY_CLEARANCE_EPSILON,
    canonical_footprint_fingerprint, extract_footprint,
};
pub use input::load_stl_mesh;
pub use model::{
    BedSize, Footprint, Mesh, PackRequest, PackResult, PackablePart, PartSource, Placement,
    PlacementRotationStep, Plate, Point3, PrinterProfile, ResolvedPart, Triangle,
};
pub use nest::nest_parts;

/// Returns the crate version compiled into this build.
pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}
