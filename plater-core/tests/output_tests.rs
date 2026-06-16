use std::io::Read;

use geo::{Coord, LineString, MultiPolygon, Polygon};
use plater_core::{
    BedSize, Footprint, Mesh, ModelTransform, PackError, PackablePart, PartSource, Placement,
    Plate, Point3, Triangle, write_multibed_3mf, write_plate_3mf,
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

    write_plate_3mf(&path, &parts, &plate).unwrap();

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

    write_multibed_3mf(&path, &parts, &plates, BedSize { x: 300.0, y: 300.0 }).unwrap();

    assert!(read_zip_entry(&path, "[Content_Types].xml").contains("<Types"));
    assert!(read_zip_entry(&path, "_rels/.rels").contains("<Relationships"));
    let model = read_zip_entry(&path, "3D/3dmodel.model");

    assert!(model.contains("xmlns:slic3rpe=\"http://schemas.slic3r.org/3mf/2017/06\""));
    assert!(model.contains("<metadata name=\"slic3rpe:Version3mf\">1</metadata>"));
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

    write_plate_3mf(&path, &parts, &plate).unwrap();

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

    write_plate_3mf(&path, &parts, &plate).unwrap();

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

    write_plate_3mf(&path, &parts, &plate).unwrap();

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

    write_plate_3mf(&path, &parts, &plate).unwrap();

    let model = read_zip_entry(&path, "3D/3dmodel.model");
    assert!(model.contains("name=\"gear&amp;&quot;&lt;&gt;\""));
}

#[test]
fn output_collision_is_hard_error() {
    let temp = tempdir().unwrap();
    let path = camino::Utf8PathBuf::from_path_buf(temp.path().join("plate_001.3mf")).unwrap();
    std::fs::write(&path, b"exists").unwrap();

    let error = write_plate_3mf(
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
