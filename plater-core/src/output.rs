use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Write as _};

use camino::Utf8Path;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

use crate::{BedSize, PackError, PackablePart, Placement, Plate, Point3};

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
    let config = build_prusa_print_config(path, bed)?;
    write_model_archive_with_entries(
        path,
        &model,
        &[ZipTextEntry {
            name: "Metadata/Slic3r_PE.config",
            content: &config,
        }],
    )
}

/// Writes all physical plates as one OrcaSlicer/Bambu-style multi-plate 3MF archive.
pub fn write_orca_multibed_3mf(
    path: &Utf8Path,
    parts: &[PackablePart],
    plates: &[Plate],
    bed: BedSize,
) -> Result<(), PackError> {
    let ids = orca_ids(path, parts, plates)?;
    let model = build_orca_multibed_model(path, parts, plates, bed, &ids)?;
    let settings = build_orca_model_settings(parts, plates, &ids);
    let project_settings = build_orca_project_settings(path, bed)?;
    write_model_archive_with_entries(
        path,
        &model,
        &[
            ZipTextEntry {
                name: "Metadata/model_settings.config",
                content: &settings,
            },
            ZipTextEntry {
                name: "Metadata/project_settings.config",
                content: &project_settings,
            },
        ],
    )
}

fn write_model_archive(path: &Utf8Path, model: &str) -> Result<(), PackError> {
    write_model_archive_with_entries(path, model, &[])
}

struct ZipTextEntry<'a> {
    name: &'a str,
    content: &'a str,
}

fn write_model_archive_with_entries(
    path: &Utf8Path,
    model: &str,
    extra_entries: &[ZipTextEntry<'_>],
) -> Result<(), PackError> {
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
    for entry in extra_entries {
        write_zip_entry(&mut zip, path, entry.name, entry.content, options)?;
    }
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

#[derive(Debug)]
struct OrcaIds {
    part_object_ids: BTreeMap<usize, usize>,
    instance_ids: BTreeMap<(usize, usize, usize), usize>,
    identify_ids: BTreeMap<(usize, usize), usize>,
}

fn orca_ids(
    path: &Utf8Path,
    parts: &[PackablePart],
    plates: &[Plate],
) -> Result<OrcaIds, PackError> {
    let part_object_ids = multibed_part_object_ids(path, parts, plates)?;
    let mut next_instance_by_part: BTreeMap<usize, usize> = BTreeMap::new();
    let mut instance_ids = BTreeMap::new();
    let mut identify_ids = BTreeMap::new();
    let mut next_identify_id = 1usize;

    for plate in plates {
        for (placement_offset, placement) in plate.placements.iter().enumerate() {
            if placement.part_index >= parts.len() {
                return Err(output_write_message(
                    path,
                    format!(
                        "placement references missing part index {}",
                        placement.part_index
                    ),
                ));
            }
            let instance_id = next_instance_by_part
                .entry(placement.part_index)
                .or_insert(0);
            instance_ids.insert(
                (plate.index, placement_offset, placement.part_index),
                *instance_id,
            );
            *instance_id += 1;
            identify_ids.insert((plate.index, placement_offset), next_identify_id);
            next_identify_id += 1;
        }
    }

    Ok(OrcaIds {
        part_object_ids,
        instance_ids,
        identify_ids,
    })
}

fn build_orca_multibed_model(
    path: &Utf8Path,
    parts: &[PackablePart],
    plates: &[Plate],
    bed: BedSize,
    ids: &OrcaIds,
) -> Result<String, PackError> {
    let mut model = String::new();
    model.push_str(r#"<?xml version="1.0" encoding="UTF-8"?>"#);
    model.push('\n');
    model.push_str(
        r#"<model unit="millimeter" xml:lang="en-US" xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02">"#,
    );
    model.push('\n');
    model.push_str("  <resources>\n");

    for (&part_index, &object_id) in &ids.part_object_ids {
        write_mesh_object(&mut model, object_id, &parts[part_index]);
    }

    model.push_str("  </resources>\n");
    model.push_str("  <build>\n");
    let total_plate_count = plates.len();
    for plate in plates {
        let (bed_x, bed_y) = orca_plate_translation(path, bed, total_plate_count, plate.index)?;
        for placement in &plate.placements {
            let object_id = ids.part_object_ids[&placement.part_index];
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

fn build_orca_model_settings(parts: &[PackablePart], plates: &[Plate], ids: &OrcaIds) -> String {
    let mut settings = String::new();
    settings.push_str(r#"<?xml version="1.0" encoding="UTF-8"?>"#);
    settings.push('\n');
    settings.push_str("<config>\n");

    for (&part_index, &object_id) in &ids.part_object_ids {
        settings.push_str(&format!("  <object id=\"{}\">\n", object_id));
        settings.push_str(&format!(
            "    <metadata key=\"name\" value=\"{}\"/>\n",
            escape_xml_attr(&parts[part_index].display_name)
        ));
        settings.push_str("  </object>\n");
    }

    for plate in plates {
        settings.push_str("  <plate>\n");
        settings.push_str(&format!(
            "    <metadata key=\"plater_id\" value=\"{}\"/>\n",
            plate.index
        ));
        settings.push_str(&format!(
            "    <metadata key=\"plater_name\" value=\"plate_{:03}\"/>\n",
            plate.index
        ));
        settings.push_str("    <metadata key=\"locked\" value=\"false\"/>\n");
        for (placement_offset, placement) in plate.placements.iter().enumerate() {
            let object_id = ids.part_object_ids[&placement.part_index];
            let instance_id =
                ids.instance_ids[&(plate.index, placement_offset, placement.part_index)];
            let identify_id = ids.identify_ids[&(plate.index, placement_offset)];
            settings.push_str("    <model_instance>\n");
            settings.push_str(&format!(
                "      <metadata key=\"object_id\" value=\"{}\"/>\n",
                object_id
            ));
            settings.push_str(&format!(
                "      <metadata key=\"instance_id\" value=\"{}\"/>\n",
                instance_id
            ));
            settings.push_str(&format!(
                "      <metadata key=\"identify_id\" value=\"{}\"/>\n",
                identify_id
            ));
            settings.push_str("    </model_instance>\n");
        }
        settings.push_str("  </plate>\n");
    }

    settings.push_str("  <assemble>\n");
    settings.push_str("  </assemble>\n");
    settings.push_str("</config>\n");
    settings
}

fn build_orca_project_settings(path: &Utf8Path, bed: BedSize) -> Result<String, PackError> {
    if !bed.x.is_finite() || !bed.y.is_finite() || bed.x <= 0.0 || bed.y <= 0.0 {
        return Err(output_write_message(
            path,
            "OrcaSlicer multi-bed output requires finite positive bed dimensions".to_owned(),
        ));
    }

    let x = format_number(bed.x);
    let y = format_number(bed.y);
    let xy = format!("{x}x{y}");
    Ok(format!(
        concat!(
            "{{\n",
            "  \"bed_exclude_area\": [\n",
            "    \"0x0\"\n",
            "  ],\n",
            "  \"printable_area\": [\n",
            "    \"0x0\",\n",
            "    \"{x}x0\",\n",
            "    \"{xy}\",\n",
            "    \"0x{y}\"\n",
            "  ],\n",
            "  \"printable_height\": \"1000\",\n",
            "  \"printer_model\": \"plater-rs\",\n",
            "  \"printer_settings_id\": \"plater-rs generated bed\",\n",
            "  \"printer_technology\": \"FFF\",\n",
            "  \"printer_variant\": \"0.4\"\n",
            "}}\n"
        ),
        x = x,
        xy = xy,
        y = y,
    ))
}

fn build_prusa_print_config(path: &Utf8Path, bed: BedSize) -> Result<String, PackError> {
    if !bed.x.is_finite() || !bed.y.is_finite() || bed.x <= 0.0 || bed.y <= 0.0 {
        return Err(output_write_message(
            path,
            "PrusaSlicer multi-bed output requires finite positive bed dimensions".to_owned(),
        ));
    }

    let x = format_number(bed.x);
    let y = format_number(bed.y);
    Ok(format!(
        concat!(
            "; generated by plater-rs\n\n",
            "; bed_shape = 0x0,{x}x0,{x}x{y},0x{y}\n",
            "; max_print_height = 1000\n",
            "; printer_model = plater-rs\n",
            "; printer_settings_id = plater-rs generated bed\n",
            "; printer_technology = FFF\n",
            "; printer_variant = 0.4\n"
        ),
        x = x,
        y = y,
    ))
}

fn write_mesh_object(model: &mut String, object_id: usize, part: &PackablePart) {
    let mesh_indices = indexed_mesh_vertices(part);

    model.push_str(&format!(
        "    <object id=\"{}\" type=\"model\" name=\"{}\">\n",
        object_id,
        escape_xml_attr(&part.display_name)
    ));
    model.push_str("      <mesh>\n");
    model.push_str("        <vertices>\n");
    for vertex in &mesh_indices.vertices {
        model.push_str(&format!(
            "          <vertex x=\"{}\" y=\"{}\" z=\"{}\"/>\n",
            format_number(f64::from(vertex.x)),
            format_number(f64::from(vertex.y)),
            format_number(f64::from(vertex.z))
        ));
    }
    model.push_str("        </vertices>\n");
    model.push_str("        <triangles>\n");
    for [v1, v2, v3] in mesh_indices.triangles {
        model.push_str(&format!(
            "          <triangle v1=\"{}\" v2=\"{}\" v3=\"{}\"/>\n",
            v1, v2, v3
        ));
    }
    model.push_str("        </triangles>\n");
    model.push_str("      </mesh>\n");
    model.push_str("    </object>\n");
}

struct IndexedMesh {
    vertices: Vec<Point3>,
    triangles: Vec<[usize; 3]>,
}

fn indexed_mesh_vertices(part: &PackablePart) -> IndexedMesh {
    let mut index_by_vertex = BTreeMap::new();
    let mut vertices = Vec::new();
    let mut triangles = Vec::with_capacity(part.mesh.triangles.len());

    for triangle in &part.mesh.triangles {
        let mut triangle_indices = [0usize; 3];
        for (slot, vertex) in triangle.vertices.into_iter().enumerate() {
            let key = vertex_key(vertex);
            let index = *index_by_vertex.entry(key).or_insert_with(|| {
                let index = vertices.len();
                vertices.push(vertex);
                index
            });
            triangle_indices[slot] = index;
        }
        triangles.push(triangle_indices);
    }

    IndexedMesh {
        vertices,
        triangles,
    }
}

fn vertex_key(vertex: Point3) -> (u32, u32, u32) {
    (
        normalized_f32_bits(vertex.x),
        normalized_f32_bits(vertex.y),
        normalized_f32_bits(vertex.z),
    )
}

fn normalized_f32_bits(value: f32) -> u32 {
    if value == 0.0 {
        0.0f32.to_bits()
    } else {
        value.to_bits()
    }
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

fn orca_plate_translation(
    path: &Utf8Path,
    bed: BedSize,
    plate_count: usize,
    plate_index: usize,
) -> Result<(f64, f64), PackError> {
    if plate_index == 0 {
        return Err(output_write_message(
            path,
            "multi-bed plate index must be one-based".to_owned(),
        ));
    }
    if plate_count == 0 || plate_index > plate_count {
        return Err(output_write_message(
            path,
            "multi-bed plate index is outside the written plate count".to_owned(),
        ));
    }
    if !bed.x.is_finite() || !bed.y.is_finite() || bed.x <= 0.0 || bed.y <= 0.0 {
        return Err(output_write_message(
            path,
            "multi-bed output requires a finite positive bed size".to_owned(),
        ));
    }

    let cols = integer_ceil_sqrt(plate_count);
    let zero_based_index = plate_index - 1;
    let row = zero_based_index / cols;
    let col = zero_based_index % cols;
    let stride_x = bed.x * 1.2;
    let stride_y = bed.y * 1.2;

    Ok((col as f64 * stride_x, -(row as f64 * stride_y)))
}

fn integer_ceil_sqrt(value: usize) -> usize {
    let mut cols = 1usize;
    while cols * cols < value {
        cols += 1;
    }
    cols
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
