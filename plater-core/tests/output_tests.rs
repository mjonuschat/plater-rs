use std::io::Read;

mod fixtures;

use geo::{Coord, LineString, MultiPolygon, Polygon};
use plater_core::{
    BedShape, BedSize, Footprint, Mesh, ModelTransform, PackError, PackablePart, PartSource,
    Placement, Plate, Point3, Triangle, write_orca_multibed_3mf, write_prusa_multibed_3mf,
    write_single_plate_3mf,
};
use tempfile::tempdir;
use zip::ZipArchive;

fn mesh_with_xy_bounds(min_x: f32, min_y: f32, max_x: f32, max_y: f32) -> Mesh {
    Mesh {
        triangles: vec![
            Triangle {
                vertices: [
                    Point3 {
                        x: min_x,
                        y: min_y,
                        z: 0.0,
                    },
                    Point3 {
                        x: max_x,
                        y: min_y,
                        z: 0.0,
                    },
                    Point3 {
                        x: max_x,
                        y: max_y,
                        z: 0.0,
                    },
                ],
            },
            Triangle {
                vertices: [
                    Point3 {
                        x: min_x,
                        y: min_y,
                        z: 0.0,
                    },
                    Point3 {
                        x: max_x,
                        y: max_y,
                        z: 0.0,
                    },
                    Point3 {
                        x: min_x,
                        y: max_y,
                        z: 0.0,
                    },
                ],
            },
        ],
    }
}

fn footprint(min_x: f64, min_y: f64, max_x: f64, max_y: f64) -> Footprint {
    let occupied = MultiPolygon(vec![Polygon::new(
        LineString::new(vec![
            Coord { x: min_x, y: min_y },
            Coord { x: max_x, y: min_y },
            Coord { x: max_x, y: max_y },
            Coord { x: min_x, y: max_y },
            Coord { x: min_x, y: min_y },
        ]),
        vec![],
    )]);

    Footprint {
        occupied,
        area: (max_x - min_x) * (max_y - min_y),
        island_count: 1,
        canonical_fingerprint: format!("{min_x:.4},{min_y:.4},{max_x:.4},{max_y:.4}"),
        simplification_tolerance: 0.0,
    }
}

fn read_zip_entry(path: &camino::Utf8Path, name: &str) -> String {
    let file = std::fs::File::open(path).unwrap();
    let mut archive = ZipArchive::new(file).unwrap();
    let mut content = String::new();
    archive
        .by_name(name)
        .unwrap()
        .read_to_string(&mut content)
        .unwrap();
    content
}

fn zip_entry_names(path: &camino::Utf8Path) -> Vec<String> {
    let file = std::fs::File::open(path).unwrap();
    let mut archive = ZipArchive::new(file).unwrap();
    let mut names = Vec::new();
    for index in 0..archive.len() {
        names.push(archive.by_index(index).unwrap().name().to_owned());
    }
    names.sort();
    names
}

fn model_vertices(model: &str) -> Vec<(f64, f64, f64)> {
    model
        .lines()
        .filter(|line| line.trim_start().starts_with("<vertex "))
        .map(|line| {
            (
                xml_attr(line, "x").parse::<f64>().unwrap(),
                xml_attr(line, "y").parse::<f64>().unwrap(),
                xml_attr(line, "z").parse::<f64>().unwrap(),
            )
        })
        .collect()
}

fn xml_attr<'a>(line: &'a str, name: &str) -> &'a str {
    let needle = format!("{name}=\"");
    let start = line.find(&needle).unwrap() + needle.len();
    let rest = &line[start..];
    &rest[..rest.find('"').unwrap()]
}

fn assert_contains_vertex(vertices: &[(f64, f64, f64)], expected: (f64, f64, f64)) {
    assert!(
        vertices.iter().any(|actual| {
            (actual.0 - expected.0).abs() < 0.000_1
                && (actual.1 - expected.1).abs() < 0.000_1
                && (actual.2 - expected.2).abs() < 0.000_1
        }),
        "missing vertex near {expected:?}; vertices={vertices:?}"
    );
}

#[test]
fn writes_component_based_3mf_zip() {
    let temp = tempdir().unwrap();
    let path = camino::Utf8PathBuf::from_path_buf(temp.path().join("plate_001.3mf")).unwrap();
    let parts = vec![PackablePart {
        display_name: "gear".to_owned(),
        source: PartSource::Path("gear.stl".into()),
        transform: ModelTransform::default(),
        mesh: mesh_with_xy_bounds(0.0, 0.0, 10.0, 10.0),
        footprint: footprint(0.0, 0.0, 10.0, 10.0),
    }];
    let plate = Plate {
        index: 1,
        placements: vec![
            Placement {
                part_index: 0,
                x: 5.0,
                y: 6.0,
                rotation_degrees: 0,
            },
            Placement {
                part_index: 0,
                x: 20.0,
                y: 6.0,
                rotation_degrees: 90,
            },
        ],
        utilization: 0.1,
    };

    write_single_plate_3mf(&path, &parts, &plate).unwrap();

    assert!(read_zip_entry(&path, "[Content_Types].xml").contains("<Types"));
    assert!(read_zip_entry(&path, "_rels/.rels").contains("<Relationships"));
    let model = read_zip_entry(&path, "3D/3dmodel.model");

    assert!(model.contains("name=\"gear\""));
    assert_eq!(
        model
            .matches("<object id=\"1\" type=\"model\" name=\"gear\"")
            .count(),
        1
    );
    assert_eq!(model.matches("<mesh>").count(), 1);
    assert_eq!(model.matches("<component ").count(), 2);
    assert_eq!(model.matches("<component objectid=\"1\"").count(), 2);
    assert!(model.contains("transform=\"1 0 0 0 1 0 0 0 1 5 6 0\""));
    assert!(model.contains("transform=\"0 1 0 -1 0 0 0 0 1 30 6 0\""));
}

#[test]
fn writer_deduplicates_shared_mesh_vertices() {
    let temp = tempdir().unwrap();
    let path = camino::Utf8PathBuf::from_path_buf(temp.path().join("plate_001.3mf")).unwrap();
    let parts = vec![PackablePart {
        display_name: "shared".to_owned(),
        source: PartSource::Path("shared.stl".into()),
        transform: ModelTransform::default(),
        mesh: mesh_with_xy_bounds(0.0, 0.0, 10.0, 10.0),
        footprint: footprint(0.0, 0.0, 10.0, 10.0),
    }];
    let plate = Plate {
        index: 1,
        placements: vec![Placement {
            part_index: 0,
            x: 5.0,
            y: 6.0,
            rotation_degrees: 0,
        }],
        utilization: 0.1,
    };

    write_single_plate_3mf(&path, &parts, &plate).unwrap();

    let model = read_zip_entry(&path, "3D/3dmodel.model");
    assert_eq!(model.matches("<vertex ").count(), 4);
    assert!(model.contains("<triangle v1=\"0\" v2=\"1\" v3=\"2\"/>"));
    assert!(model.contains("<triangle v1=\"0\" v2=\"2\" v3=\"3\"/>"));
}

#[test]
fn writes_prusa_style_multibed_3mf_zip() {
    let temp = tempdir().unwrap();
    let path = camino::Utf8PathBuf::from_path_buf(temp.path().join("brackets.3mf")).unwrap();
    let parts = vec![PackablePart {
        display_name: "gear".to_owned(),
        source: PartSource::Path("gear.stl".into()),
        transform: ModelTransform::default(),
        mesh: mesh_with_xy_bounds(0.0, 0.0, 10.0, 10.0),
        footprint: footprint(0.0, 0.0, 10.0, 10.0),
    }];
    let plates = vec![
        Plate {
            index: 1,
            placements: vec![Placement {
                part_index: 0,
                x: 5.0,
                y: 6.0,
                rotation_degrees: 0,
            }],
            utilization: 0.1,
        },
        Plate {
            index: 2,
            placements: vec![Placement {
                part_index: 0,
                x: 5.0,
                y: 6.0,
                rotation_degrees: 90,
            }],
            utilization: 0.1,
        },
        Plate {
            index: 3,
            placements: vec![Placement {
                part_index: 0,
                x: 5.0,
                y: 6.0,
                rotation_degrees: 0,
            }],
            utilization: 0.1,
        },
        Plate {
            index: 4,
            placements: vec![Placement {
                part_index: 0,
                x: 5.0,
                y: 6.0,
                rotation_degrees: 0,
            }],
            utilization: 0.1,
        },
    ];

    write_prusa_multibed_3mf(&path, &parts, &plates, BedSize { x: 300.0, y: 300.0 }).unwrap();

    assert_eq!(
        zip_entry_names(&path),
        vec![
            "3D/3dmodel.model".to_owned(),
            "Metadata/Slic3r_PE.config".to_owned(),
            "[Content_Types].xml".to_owned(),
            "_rels/.rels".to_owned(),
        ]
    );
    assert!(read_zip_entry(&path, "[Content_Types].xml").contains("<Types"));
    assert!(read_zip_entry(&path, "_rels/.rels").contains("<Relationships"));
    let model = read_zip_entry(&path, "3D/3dmodel.model");
    let config = read_zip_entry(&path, "Metadata/Slic3r_PE.config");

    assert!(model.contains("xmlns:slic3rpe=\"http://schemas.slic3r.org/3mf/2017/06\""));
    assert!(model.contains("<metadata name=\"slic3rpe:Version3mf\">1</metadata>"));
    assert!(config.contains("; bed_shape = 0x0,300x0,300x300,0x300"));
    assert!(config.contains("; max_print_height = 1000"));
    assert!(config.contains("; printer_settings_id = plater-rs generated bed"));
    assert_eq!(
        model
            .matches("<object id=\"1\" type=\"model\" name=\"gear\"")
            .count(),
        1
    );
    assert_eq!(model.matches("<mesh>").count(), 1);
    assert_eq!(model.matches("<components>").count(), 0);
    assert_eq!(model.matches("<item ").count(), 4);
    assert!(model.contains("transform=\"1 0 0 0 1 0 0 0 1 5 6 0\" printable=\"1\""));
    assert!(model.contains("transform=\"0 1 0 -1 0 0 0 0 1 415 6 0\" printable=\"1\""));
    assert!(model.contains("transform=\"1 0 0 0 1 0 0 0 1 5 406 0\" printable=\"1\""));
    assert!(model.contains("transform=\"1 0 0 0 1 0 0 0 1 405 406 0\" printable=\"1\""));
}

#[test]
fn writes_orca_style_multibed_3mf_zip() {
    let temp = tempdir().unwrap();
    let path = camino::Utf8PathBuf::from_path_buf(temp.path().join("orca.3mf")).unwrap();
    let parts = vec![PackablePart {
        display_name: "gear&one".to_owned(),
        source: PartSource::Path("gear.stl".into()),
        transform: ModelTransform::default(),
        mesh: mesh_with_xy_bounds(0.0, 0.0, 10.0, 10.0),
        footprint: footprint(0.0, 0.0, 10.0, 10.0),
    }];
    let plates = vec![
        Plate {
            index: 1,
            placements: vec![Placement {
                part_index: 0,
                x: 5.0,
                y: 6.0,
                rotation_degrees: 0,
            }],
            utilization: 0.1,
        },
        Plate {
            index: 2,
            placements: vec![Placement {
                part_index: 0,
                x: 7.0,
                y: 8.0,
                rotation_degrees: 90,
            }],
            utilization: 0.1,
        },
        Plate {
            index: 3,
            placements: vec![Placement {
                part_index: 0,
                x: 9.0,
                y: 10.0,
                rotation_degrees: 0,
            }],
            utilization: 0.1,
        },
    ];

    write_orca_multibed_3mf(&path, &parts, &plates, BedSize { x: 300.0, y: 300.0 }).unwrap();

    assert_eq!(
        zip_entry_names(&path),
        vec![
            "3D/3dmodel.model".to_owned(),
            "Metadata/model_settings.config".to_owned(),
            "Metadata/project_settings.config".to_owned(),
            "[Content_Types].xml".to_owned(),
            "_rels/.rels".to_owned(),
        ]
    );
    let content_types = read_zip_entry(&path, "[Content_Types].xml");
    let model = read_zip_entry(&path, "3D/3dmodel.model");
    let settings = read_zip_entry(&path, "Metadata/model_settings.config");
    let project_settings = read_zip_entry(&path, "Metadata/project_settings.config");

    assert!(content_types.contains("Extension=\"model\""));
    assert!(!content_types.contains("Extension=\"config\""));
    assert_eq!(model.matches("<mesh>").count(), 1);
    assert!(model.contains("transform=\"1 0 0 0 1 0 0 0 1 5 6 0\" printable=\"1\""));
    assert!(model.contains("transform=\"0 1 0 -1 0 0 0 0 1 377 8 0\" printable=\"1\""));
    assert!(model.contains("transform=\"1 0 0 0 1 0 0 0 1 9 -350 0\" printable=\"1\""));
    assert!(settings.contains("<config>"));
    assert!(settings.contains("<object id=\"1\">"));
    assert!(settings.contains("key=\"name\" value=\"gear&amp;one\""));
    assert_eq!(settings.matches("<plate>").count(), 3);
    assert!(settings.contains("key=\"plater_id\" value=\"1\""));
    assert!(settings.contains("key=\"plater_id\" value=\"2\""));
    assert!(settings.contains("key=\"plater_id\" value=\"3\""));
    assert_eq!(settings.matches("<model_instance>").count(), 3);
    assert!(settings.contains("key=\"object_id\" value=\"1\""));
    assert!(settings.contains("key=\"instance_id\" value=\"0\""));
    assert!(settings.contains("key=\"instance_id\" value=\"1\""));
    assert!(settings.contains("key=\"instance_id\" value=\"2\""));
    assert!(settings.contains("key=\"identify_id\" value=\"1\""));
    assert!(settings.contains("key=\"identify_id\" value=\"2\""));
    assert!(settings.contains("key=\"identify_id\" value=\"3\""));
    assert!(settings.contains("<assemble>"));
    assert!(project_settings.contains("\"printable_area\""));
    assert!(project_settings.contains("\"300x300\""));
    assert!(project_settings.contains("\"printer_settings_id\""));
    assert!(!settings.contains("filament"));
    assert!(!settings.contains("gcode"));
    assert!(!settings.contains("thumbnail"));
}

#[test]
fn rotation_transform_compensates_for_rotated_min_corner() {
    let temp = tempdir().unwrap();
    let path = camino::Utf8PathBuf::from_path_buf(temp.path().join("plate_001.3mf")).unwrap();
    let parts = vec![PackablePart {
        display_name: "bar".to_owned(),
        source: PartSource::Path("bar.stl".into()),
        transform: ModelTransform::default(),
        mesh: mesh_with_xy_bounds(0.0, 0.0, 30.0, 10.0),
        footprint: footprint(0.0, 0.0, 30.0, 10.0),
    }];
    let plate = Plate {
        index: 1,
        placements: vec![Placement {
            part_index: 0,
            x: 0.0,
            y: 0.0,
            rotation_degrees: 90,
        }],
        utilization: 0.1,
    };

    write_single_plate_3mf(&path, &parts, &plate).unwrap();

    let model = read_zip_entry(&path, "3D/3dmodel.model");
    assert!(model.contains("transform=\"0 1 0 -1 0 0 0 0 1 10 0 0\""));
}

#[test]
fn angle_zero_transform_compensates_for_non_origin_mesh() {
    let temp = tempdir().unwrap();
    let path = camino::Utf8PathBuf::from_path_buf(temp.path().join("plate_001.3mf")).unwrap();
    let parts = vec![PackablePart {
        display_name: "offset_square".to_owned(),
        source: PartSource::Path("offset_square.stl".into()),
        transform: ModelTransform::default(),
        mesh: mesh_with_xy_bounds(5.0, 5.0, 15.0, 15.0),
        footprint: footprint(5.0, 5.0, 15.0, 15.0),
    }];
    let plate = Plate {
        index: 1,
        placements: vec![Placement {
            part_index: 0,
            x: 0.0,
            y: 0.0,
            rotation_degrees: 0,
        }],
        utilization: 0.1,
    };

    write_single_plate_3mf(&path, &parts, &plate).unwrap();

    let model = read_zip_entry(&path, "3D/3dmodel.model");
    assert!(model.contains("transform=\"1 0 0 0 1 0 0 0 1 -5 -5 0\""));
}

#[test]
fn rotation_transform_compensates_for_non_origin_mesh() {
    let temp = tempdir().unwrap();
    let path = camino::Utf8PathBuf::from_path_buf(temp.path().join("plate_001.3mf")).unwrap();
    let parts = vec![PackablePart {
        display_name: "offset_square".to_owned(),
        source: PartSource::Path("offset_square.stl".into()),
        transform: ModelTransform::default(),
        mesh: mesh_with_xy_bounds(5.0, 5.0, 15.0, 15.0),
        footprint: footprint(5.0, 5.0, 15.0, 15.0),
    }];
    let plate = Plate {
        index: 1,
        placements: vec![Placement {
            part_index: 0,
            x: 2.0,
            y: 3.0,
            rotation_degrees: 90,
        }],
        utilization: 0.1,
    };

    write_single_plate_3mf(&path, &parts, &plate).unwrap();

    let model = read_zip_entry(&path, "3D/3dmodel.model");
    assert!(model.contains("transform=\"0 1 0 -1 0 0 0 0 1 17 -2 0\""));
}

#[test]
fn escapes_display_name_xml_attribute_values() {
    let temp = tempdir().unwrap();
    let path = camino::Utf8PathBuf::from_path_buf(temp.path().join("plate_001.3mf")).unwrap();
    let parts = vec![PackablePart {
        display_name: "gear&\"<>".to_owned(),
        source: PartSource::Path("gear.stl".into()),
        transform: ModelTransform::default(),
        mesh: mesh_with_xy_bounds(0.0, 0.0, 10.0, 10.0),
        footprint: footprint(0.0, 0.0, 10.0, 10.0),
    }];
    let plate = Plate {
        index: 1,
        placements: vec![Placement {
            part_index: 0,
            x: 0.0,
            y: 0.0,
            rotation_degrees: 0,
        }],
        utilization: 0.1,
    };

    write_single_plate_3mf(&path, &parts, &plate).unwrap();

    let model = read_zip_entry(&path, "3D/3dmodel.model");
    assert!(model.contains("name=\"gear&amp;&quot;&lt;&gt;\""));
}

#[test]
fn output_collision_is_hard_error() {
    let temp = tempdir().unwrap();
    let path = camino::Utf8PathBuf::from_path_buf(temp.path().join("plate_001.3mf")).unwrap();
    std::fs::write(&path, b"exists").unwrap();

    let error = write_single_plate_3mf(
        &path,
        &[],
        &Plate {
            index: 1,
            placements: vec![],
            utilization: 0.0,
        },
    )
    .unwrap_err();

    assert!(matches!(error, PackError::OutputExists { .. }));
}

#[test]
fn writer_outputs_baked_model_transform_and_keeps_placement_transform_cardinal() {
    use plater_core::{PackRequest, PlacementRotationStep, PrinterProfile, ResolvedPart, pack};

    let temp = tempdir().unwrap();
    let source = camino::Utf8PathBuf::from_path_buf(temp.path().join("rect.stl")).unwrap();
    fixtures::write_ascii_rect_stl(&source, 20.0, 10.0, 5.0);

    let result = pack(PackRequest {
        set_name: "brackets".to_owned(),
        printer: PrinterProfile {
            name: "mk4".to_owned(),
            bed: BedSize { x: 25.0, y: 25.0 },
            bed_shape: BedShape::Rectangle,
            constraints: Default::default(),
        },
        spacing: 0.0,
        rotation_step: PlacementRotationStep::None,
        parts: vec![ResolvedPart {
            display_name: "rect".to_owned(),
            source: PartSource::Path(source),
            quantity: 1,
            transform: ModelTransform {
                model_rotation_degrees: 90,
                scale_percent: 50,
            },
        }],
    })
    .unwrap();
    let output = camino::Utf8PathBuf::from_path_buf(temp.path().join("plate_001.3mf")).unwrap();

    write_single_plate_3mf(&output, &result.parts, &result.plates[0]).unwrap();

    let model = read_zip_entry(&output, "3D/3dmodel.model");
    assert_eq!(model.matches("<mesh>").count(), 1);
    assert!(model.contains("name=\"rect\""));
    let vertices = model_vertices(&model);
    assert_contains_vertex(&vertices, (0.0, 0.0, 0.0));
    assert_contains_vertex(&vertices, (0.0, 10.0, 0.0));
    assert_contains_vertex(&vertices, (-5.0, 10.0, 0.0));
    assert!(model.contains("transform=\"1 0 0 0 1 0 0 0 1 "));
}
