use std::collections::{BTreeMap, BTreeSet};

use camino::Utf8Path;

use super::package::output_write_message;
use crate::{PackError, PackablePart, Placement, Plate, Point3};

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

pub(super) fn build_plate_model(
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

pub(super) fn multibed_part_object_ids(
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

pub(super) fn write_mesh_object(model: &mut String, object_id: usize, part: &PackablePart) {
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

pub(super) fn placement_transform(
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

pub(super) fn escape_xml_attr(value: &str) -> String {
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

pub(super) fn format_number(value: f64) -> String {
    if value == 0.0 {
        "0".to_owned()
    } else {
        value.to_string()
    }
}
