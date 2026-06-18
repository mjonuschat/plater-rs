use std::collections::BTreeMap;

use camino::Utf8Path;

use super::mesh::{
    escape_xml_attr, format_number, multibed_part_object_ids, placement_transform,
    write_mesh_object,
};
use super::package::{ZipTextEntry, output_write_message, write_model_archive_with_entries};
use crate::{BedSize, PackError, PackablePart, Plate};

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

    let cols = super::layout::integer_ceil_sqrt(plate_count);
    let zero_based_index = plate_index - 1;
    let row = zero_based_index / cols;
    let col = zero_based_index % cols;
    let stride_x = bed.x * 1.2;
    let stride_y = bed.y * 1.2;

    Ok((col as f64 * stride_x, -(row as f64 * stride_y)))
}
