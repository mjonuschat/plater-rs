use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Write as _};

use camino::Utf8Path;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

use crate::{BedSize, PackError, PackablePart, Placement, Plate};

/// Writes one physical plate as a 3MF archive.
pub fn write_single_plate_3mf(
    path: &Utf8Path,
    parts: &[PackablePart],
    plate: &Plate,
) -> Result<(), PackError> {
    let model = build_plate_model(path, parts, plate)?;
    write_model_archive(path, &model)
}

/// Writes all physical plates as one PrusaSlicer-style multi-bed 3MF archive.
pub fn write_prusa_multibed_3mf(
    path: &Utf8Path,
    parts: &[PackablePart],
    plates: &[Plate],
    bed: BedSize,
) -> Result<(), PackError> {
    let model = build_multibed_model(path, parts, plates, bed)?;
    write_model_archive(path, &model)
}

fn write_model_archive(path: &Utf8Path, model: &str) -> Result<(), PackError> {
    if let Some(parent) = path.parent()
        && !parent.as_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|error| output_write_error(path, error))?;
    }

    let file = create_output_file(path)?;
    let mut zip = ZipWriter::new(file);
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);

    write_zip_entry(
        &mut zip,
        path,
        "[Content_Types].xml",
        CONTENT_TYPES,
        options,
    )?;
    write_zip_entry(&mut zip, path, "_rels/.rels", RELATIONSHIPS, options)?;
    write_zip_entry(&mut zip, path, "3D/3dmodel.model", model, options)?;
    zip.finish()
        .map_err(|error| output_write_error(path, error))?;

    Ok(())
}

const CONTENT_TYPES: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
  <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
  <Default Extension="model" ContentType="application/vnd.ms-package.3dmanufacturing-3dmodel+xml"/>
</Types>
"#;

const RELATIONSHIPS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rel0" Type="http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel" Target="/3D/3dmodel.model"/>
</Relationships>
"#;

#[derive(Debug, Clone, Copy)]
struct Rotation {
    cos: i8,
    sin: i8,
}

impl Rotation {
    fn for_degrees(degrees: u16) -> Option<Self> {
        match degrees % 360 {
            0 => Some(Self { cos: 1, sin: 0 }),
            90 => Some(Self { cos: 0, sin: 1 }),
            180 => Some(Self { cos: -1, sin: 0 }),
            270 => Some(Self { cos: 0, sin: -1 }),
            _ => None,
        }
    }

    fn rotate_xy(self, x: f64, y: f64) -> (f64, f64) {
        let cos = f64::from(self.cos);
        let sin = f64::from(self.sin);
        (x * cos - y * sin, x * sin + y * cos)
    }

    fn transform_prefix(self) -> String {
        format!(
            "{} {} 0 {} {} 0 0 0 1",
            self.cos, self.sin, -self.sin, self.cos
        )
    }
}

fn build_plate_model(
    path: &Utf8Path,
    parts: &[PackablePart],
    plate: &Plate,
) -> Result<String, PackError> {
    let part_object_ids = part_object_ids(path, parts, plate)?;
    let plate_object_id = part_object_ids.len() + 1;
    let plate_name = format!("plate_{:03}", plate.index);

    let mut model = String::new();
    model.push_str(r#"<?xml version="1.0" encoding="UTF-8"?>"#);
    model.push('\n');
    model.push_str(
        r#"<model unit="millimeter" xml:lang="en-US" xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02">"#,
    );
    model.push('\n');
    model.push_str("  <resources>\n");

    for (&part_index, &object_id) in &part_object_ids {
        write_mesh_object(&mut model, object_id, &parts[part_index]);
    }

    model.push_str(&format!(
        "    <object id=\"{}\" type=\"model\" name=\"{}\">\n",
        plate_object_id,
        escape_xml_attr(&plate_name)
    ));
    model.push_str("      <components>\n");
    for placement in &plate.placements {
        let object_id = part_object_ids[&placement.part_index];
        let transform = component_transform(path, &parts[placement.part_index], *placement)?;
        model.push_str(&format!(
            "        <component objectid=\"{}\" transform=\"{}\"/>\n",
            object_id, transform
        ));
    }
    model.push_str("      </components>\n");
    model.push_str("    </object>\n");
    model.push_str("  </resources>\n");
    model.push_str("  <build>\n");
    model.push_str(&format!("    <item objectid=\"{}\"/>\n", plate_object_id));
    model.push_str("  </build>\n");
    model.push_str("</model>\n");

    Ok(model)
}

fn build_multibed_model(
    path: &Utf8Path,
    parts: &[PackablePart],
    plates: &[Plate],
    bed: BedSize,
) -> Result<String, PackError> {
    let part_object_ids = multibed_part_object_ids(path, parts, plates)?;

    let mut model = String::new();
    model.push_str(r#"<?xml version="1.0" encoding="UTF-8"?>"#);
    model.push('\n');
    model.push_str(
        r#"<model unit="millimeter" xml:lang="en-US" xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02" xmlns:slic3rpe="http://schemas.slic3r.org/3mf/2017/06">"#,
    );
    model.push('\n');
    model.push_str("  <metadata name=\"slic3rpe:Version3mf\">1</metadata>\n");
    model.push_str("  <resources>\n");

    for (&part_index, &object_id) in &part_object_ids {
        write_mesh_object(&mut model, object_id, &parts[part_index]);
    }

    model.push_str("  </resources>\n");
    model.push_str("  <build>\n");
    for plate in plates {
        let (bed_x, bed_y) = multibed_plate_translation(path, bed, plate.index)?;
        for placement in &plate.placements {
            let object_id = part_object_ids[&placement.part_index];
            let transform =
                placement_transform(path, &parts[placement.part_index], *placement, bed_x, bed_y)?;
            model.push_str(&format!(
                "    <item objectid=\"{}\" transform=\"{}\" printable=\"1\"/>\n",
                object_id, transform
            ));
        }
    }
    model.push_str("  </build>\n");
    model.push_str("</model>\n");

    Ok(model)
}

fn part_object_ids(
    path: &Utf8Path,
    parts: &[PackablePart],
    plate: &Plate,
) -> Result<BTreeMap<usize, usize>, PackError> {
    let mut used_part_indices = BTreeSet::new();
    for placement in &plate.placements {
        if placement.part_index >= parts.len() {
            return Err(output_write_message(
                path,
                format!(
                    "placement references missing part index {}",
                    placement.part_index
                ),
            ));
        }
        used_part_indices.insert(placement.part_index);
    }

    Ok(used_part_indices
        .into_iter()
        .enumerate()
        .map(|(offset, part_index)| (part_index, offset + 1))
        .collect())
}

fn multibed_part_object_ids(
    path: &Utf8Path,
    parts: &[PackablePart],
    plates: &[Plate],
) -> Result<BTreeMap<usize, usize>, PackError> {
    let mut used_part_indices = BTreeSet::new();
    for plate in plates {
        for placement in &plate.placements {
            if placement.part_index >= parts.len() {
                return Err(output_write_message(
                    path,
                    format!(
                        "placement references missing part index {}",
                        placement.part_index
                    ),
                ));
            }
            used_part_indices.insert(placement.part_index);
        }
    }

    Ok(used_part_indices
        .into_iter()
        .enumerate()
        .map(|(offset, part_index)| (part_index, offset + 1))
        .collect())
}

fn write_mesh_object(model: &mut String, object_id: usize, part: &PackablePart) {
    model.push_str(&format!(
        "    <object id=\"{}\" type=\"model\" name=\"{}\">\n",
        object_id,
        escape_xml_attr(&part.display_name)
    ));
    model.push_str("      <mesh>\n");
    model.push_str("        <vertices>\n");
    for triangle in &part.mesh.triangles {
        for vertex in triangle.vertices {
            model.push_str(&format!(
                "          <vertex x=\"{}\" y=\"{}\" z=\"{}\"/>\n",
                format_number(f64::from(vertex.x)),
                format_number(f64::from(vertex.y)),
                format_number(f64::from(vertex.z))
            ));
        }
    }
    model.push_str("        </vertices>\n");
    model.push_str("        <triangles>\n");
    for index in 0..part.mesh.triangles.len() {
        let base = index * 3;
        model.push_str(&format!(
            "          <triangle v1=\"{}\" v2=\"{}\" v3=\"{}\"/>\n",
            base,
            base + 1,
            base + 2
        ));
    }
    model.push_str("        </triangles>\n");
    model.push_str("      </mesh>\n");
    model.push_str("    </object>\n");
}

fn component_transform(
    path: &Utf8Path,
    part: &PackablePart,
    placement: Placement,
) -> Result<String, PackError> {
    placement_transform(path, part, placement, 0.0, 0.0)
}

fn placement_transform(
    path: &Utf8Path,
    part: &PackablePart,
    placement: Placement,
    offset_x: f64,
    offset_y: f64,
) -> Result<String, PackError> {
    let rotation = Rotation::for_degrees(placement.rotation_degrees).ok_or_else(|| {
        output_write_message(
            path,
            format!(
                "unsupported placement rotation {}",
                placement.rotation_degrees
            ),
        )
    })?;

    let Some((min_x, min_y)) = rotated_footprint_min(part, rotation) else {
        return Err(output_write_message(
            path,
            format!("part has empty footprint: {}", part.display_name),
        ));
    };
    let translate_x = offset_x + placement.x - min_x;
    let translate_y = offset_y + placement.y - min_y;
    if !translate_x.is_finite() || !translate_y.is_finite() {
        return Err(output_write_message(
            path,
            format!("placement transform is not finite: {}", part.display_name),
        ));
    }

    Ok(format!(
        "{} {} {} 0",
        rotation.transform_prefix(),
        format_number(translate_x),
        format_number(translate_y)
    ))
}

fn multibed_plate_translation(
    path: &Utf8Path,
    bed: BedSize,
    plate_index: usize,
) -> Result<(f64, f64), PackError> {
    if plate_index == 0 {
        return Err(output_write_message(
            path,
            "multi-bed plate index must be one-based".to_owned(),
        ));
    }
    if !bed.x.is_finite() || !bed.y.is_finite() || bed.x <= 0.0 || bed.y <= 0.0 {
        return Err(output_write_message(
            path,
            "multi-bed output requires a finite positive bed size".to_owned(),
        ));
    }

    let zero_based_index = plate_index - 1;
    let (grid_x, grid_y) = prusa_bed_grid_coords(zero_based_index);
    let gap = (bed.x.hypot(bed.y) * 0.3).min(100.0);
    Ok((grid_x as f64 * (bed.x + gap), grid_y as f64 * (bed.y + gap)))
}

fn prusa_bed_grid_coords(zero_based_index: usize) -> (usize, usize) {
    if zero_based_index == 0 {
        return (0, 0);
    }

    let id = zero_based_index + 1;
    let mut square = 1usize;
    while (square + 1) * (square + 1) < id {
        square += 1;
    }

    let offset = id - square * square;
    if offset <= square {
        (square, offset - 1)
    } else {
        (offset - square - 1, square)
    }
}

fn rotated_footprint_min(part: &PackablePart, rotation: Rotation) -> Option<(f64, f64)> {
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;

    for polygon in &part.footprint.occupied.0 {
        for coord in &polygon.exterior().0 {
            let (x, y) = rotation.rotate_xy(coord.x, coord.y);
            min_x = min_x.min(x);
            min_y = min_y.min(y);
        }
        for ring in polygon.interiors() {
            for coord in &ring.0 {
                let (x, y) = rotation.rotate_xy(coord.x, coord.y);
                min_x = min_x.min(x);
                min_y = min_y.min(y);
            }
        }
    }

    min_x.is_finite().then_some((min_x, min_y))
}

fn create_output_file(path: &Utf8Path) -> Result<File, PackError> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|error| {
            if error.kind() == ErrorKind::AlreadyExists {
                PackError::OutputExists {
                    path: path.to_path_buf(),
                }
            } else {
                output_write_error(path, error)
            }
        })
}

fn write_zip_entry(
    zip: &mut ZipWriter<File>,
    path: &Utf8Path,
    name: &str,
    content: &str,
    options: SimpleFileOptions,
) -> Result<(), PackError> {
    zip.start_file(name, options)
        .map_err(|error| output_write_error(path, error))?;
    zip.write_all(content.as_bytes())
        .map_err(|error| output_write_error(path, error))
}

fn escape_xml_attr(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for character in value.chars() {
        match character {
            '&' => escaped.push_str("&amp;"),
            '"' => escaped.push_str("&quot;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            _ => escaped.push(character),
        }
    }
    escaped
}

fn format_number(value: f64) -> String {
    if value == 0.0 {
        "0".to_owned()
    } else {
        value.to_string()
    }
}

fn output_write_error(path: &Utf8Path, error: impl std::fmt::Display) -> PackError {
    output_write_message(path, error.to_string())
}

fn output_write_message(path: &Utf8Path, message: String) -> PackError {
    PackError::OutputWrite {
        path: path.to_path_buf(),
        message,
    }
}
