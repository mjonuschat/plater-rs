use camino::Utf8Path;

use super::mesh::build_plate_model;
use super::package::write_model_archive;
use crate::{PackError, PackablePart, Plate};

/// Writes one physical plate as a 3MF archive.
pub fn write_single_plate_3mf(
    path: &Utf8Path,
    parts: &[PackablePart],
    plate: &Plate,
) -> Result<(), PackError> {
    let model = build_plate_model(path, parts, plate)?;
    write_model_archive(path, &model)
}
