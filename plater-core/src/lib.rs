//! Core packing pipeline for plater-rs.

mod diagnostics;
mod footprint;
mod input;
mod model;
mod nest;
mod output;
mod progress;
mod transform;

pub use diagnostics::{PackError, PackWarning};
pub use footprint::{
    CANDIDATE_QUANTIZATION_STEP, FOOTPRINT_SIMPLIFICATION_TOLERANCE, FootprintResult,
    GEOMETRY_CLEARANCE_EPSILON, canonical_footprint_fingerprint, extract_footprint,
};
pub use input::load_stl_mesh;
pub use model::{
    BedConstraints, BedMargins, BedShape, BedSize, Footprint, KeepOutZone, Mesh, ModelTransform,
    PackRequest, PackResult, PackablePart, PartSource, Placement, PlacementRotationStep, Plate,
    Point3, PrinterProfile, ResolvedPart, Triangle, UsableRect,
};
pub use nest::{nest_parts, nest_parts_with_progress};
pub use output::{write_orca_multibed_3mf, write_prusa_multibed_3mf, write_single_plate_3mf};
pub use progress::PackProgress;

use crate::transform::apply_model_transform;

/// Runs the v0.1 core packing pipeline for one resolved set.
pub fn pack(request: PackRequest) -> Result<PackResult, PackError> {
    pack_with_progress(request, &|_| {})
}

/// Runs the core packing pipeline and reports coarse progress events.
pub fn pack_with_progress(
    request: PackRequest,
    progress: &(dyn Fn(PackProgress) + Sync),
) -> Result<PackResult, PackError> {
    let mut parts = Vec::new();
    let mut instance_indices = Vec::new();
    let mut warnings = Vec::new();
    let total_parts = request.parts.len();

    for (resolved_index, resolved) in request.parts.into_iter().enumerate() {
        let PartSource::Path(path) = &resolved.source;
        let source_mesh = load_stl_mesh(path)?;
        let mesh = apply_model_transform(&resolved.display_name, &source_mesh, resolved.transform)?;
        let footprint = extract_footprint(&resolved.display_name, &mesh)?;
        warnings.extend(footprint.warnings);

        let part_index = parts.len();
        let quantity = resolved.quantity;
        let display_name = resolved.display_name.clone();
        progress(PackProgress::PartPrepared {
            current: resolved_index + 1,
            total: total_parts,
            display_name,
        });
        parts.push(PackablePart {
            display_name: resolved.display_name,
            source: resolved.source,
            transform: resolved.transform,
            mesh,
            footprint: footprint.footprint,
        });
        instance_indices.extend(std::iter::repeat_n(part_index, quantity));
    }

    progress(PackProgress::PackingStarted {
        instance_count: instance_indices.len(),
    });

    let nest_result = crate::nest::nest_parts_with_progress_result(
        &request.printer,
        request.spacing,
        request.rotation_step,
        &parts,
        &instance_indices,
        progress,
    )?;
    warnings.extend(nest_result.warnings);
    let plates = nest_result.plates;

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
