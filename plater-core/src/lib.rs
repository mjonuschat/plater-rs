//! Core packing pipeline for plater-rs.

mod diagnostics;
mod footprint;
mod input;
mod model;
mod nest;
mod output;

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
pub use output::write_plate_3mf;

/// Runs the v0.1 core packing pipeline for one resolved set.
pub fn pack(request: PackRequest) -> Result<PackResult, PackError> {
    let mut parts = Vec::new();
    let mut instance_indices = Vec::new();
    let mut warnings = Vec::new();

    for resolved in request.parts {
        let PartSource::Path(path) = &resolved.source;
        let mesh = load_stl_mesh(path)?;
        let footprint = extract_footprint(&resolved.display_name, &mesh)?;
        warnings.extend(footprint.warnings);

        let part_index = parts.len();
        let quantity = resolved.quantity;
        parts.push(PackablePart {
            display_name: resolved.display_name,
            source: resolved.source,
            mesh,
            footprint: footprint.footprint,
        });
        instance_indices.extend(std::iter::repeat_n(part_index, quantity));
    }

    let plates = nest_parts(
        &request.printer,
        request.spacing,
        request.rotation_step,
        &parts,
        &instance_indices,
    )?;

    Ok(PackResult {
        parts,
        plates,
        warnings,
    })
}

/// Returns the crate version compiled into this build.
pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}
