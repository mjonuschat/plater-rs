use geo::{Coord, LineString, MultiPolygon, Polygon};
use plater_core::{Mesh, PackWarning, Point3, Triangle, extract_footprint};

fn tri(a: (f32, f32), b: (f32, f32), c: (f32, f32)) -> Triangle {
    Triangle {
        vertices: [
            Point3 {
                x: a.0,
                y: a.1,
                z: 0.0,
            },
            Point3 {
                x: b.0,
                y: b.1,
                z: 0.0,
            },
            Point3 {
                x: c.0,
                y: c.1,
                z: 0.0,
            },
        ],
    }
}

#[test]
fn extracts_square_area_from_projected_triangles() {
    let mesh = Mesh {
        triangles: vec![
            tri((0.0, 0.0), (10.0, 0.0), (10.0, 10.0)),
            tri((0.0, 0.0), (10.0, 10.0), (0.0, 10.0)),
        ],
    };

    let result = extract_footprint("square", &mesh).unwrap();

    assert!(result.warnings.is_empty());
    assert_eq!(result.footprint.island_count, 1);
    assert!((result.footprint.area - 100.0).abs() < 0.001);
}

#[test]
fn projected_triangle_winding_does_not_change_occupied_area() {
    let mesh = Mesh {
        triangles: vec![
            tri((0.0, 0.0), (10.0, 0.0), (10.0, 10.0)),
            tri((0.0, 0.0), (0.0, 10.0), (10.0, 10.0)),
        ],
    };

    let result = extract_footprint("mixed-winding-square", &mesh).unwrap();

    assert!(result.warnings.is_empty());
    assert_eq!(result.footprint.island_count, 1);
    assert!((result.footprint.area - 100.0).abs() < 0.001);
}

#[test]
fn preserves_through_hole() {
    let mesh = Mesh {
        triangles: vec![
            tri((0.0, 0.0), (40.0, 0.0), (40.0, 12.0)),
            tri((0.0, 0.0), (40.0, 12.0), (0.0, 12.0)),
            tri((0.0, 28.0), (40.0, 28.0), (40.0, 40.0)),
            tri((0.0, 28.0), (40.0, 40.0), (0.0, 40.0)),
            tri((0.0, 12.0), (12.0, 12.0), (12.0, 28.0)),
            tri((0.0, 12.0), (12.0, 28.0), (0.0, 28.0)),
            tri((28.0, 12.0), (40.0, 12.0), (40.0, 28.0)),
            tri((28.0, 12.0), (40.0, 28.0), (28.0, 28.0)),
        ],
    };

    let result = extract_footprint("frame", &mesh).unwrap();

    assert_eq!(result.footprint.occupied.0.len(), 1);
    assert_eq!(result.footprint.occupied.0[0].interiors().len(), 1);
    assert!((result.footprint.area - 1344.0).abs() < 0.001);
}

#[test]
fn preserves_multi_islands_without_envelope() {
    let mesh = Mesh {
        triangles: vec![
            tri((0.0, 0.0), (10.0, 0.0), (0.0, 10.0)),
            tri((30.0, 0.0), (40.0, 0.0), (30.0, 10.0)),
        ],
    };

    let result = extract_footprint("multi", &mesh).unwrap();

    assert_eq!(
        result.warnings,
        vec![PackWarning::MultiIslandFootprint {
            part: "multi".to_owned()
        }]
    );
    assert_eq!(result.footprint.island_count, 2);
    assert!(result.footprint.area < 200.0);
}

#[test]
fn drops_degenerate_projected_triangles() {
    let mesh = Mesh {
        triangles: vec![
            tri((0.0, 0.0), (10.0, 0.0), (10.0, 10.0)),
            tri((0.0, 0.0), (10.0, 10.0), (0.0, 10.0)),
            tri((1.0, 1.0), (2.0, 2.0), (3.0, 3.0)),
        ],
    };

    let result = extract_footprint("square", &mesh).unwrap();

    assert!((result.footprint.area - 100.0).abs() < 0.001);
}

#[test]
fn canonical_fingerprint_is_stable_for_ring_start_vertex() {
    let first = MultiPolygon(vec![Polygon::new(
        LineString::new(vec![
            Coord { x: 0.0, y: 0.0 },
            Coord { x: 10.0, y: 0.0 },
            Coord { x: 10.0, y: 10.0 },
            Coord { x: 0.0, y: 10.0 },
            Coord { x: 0.0, y: 0.0 },
        ]),
        vec![],
    )]);
    let second = MultiPolygon(vec![Polygon::new(
        LineString::new(vec![
            Coord { x: 10.0, y: 10.0 },
            Coord { x: 0.0, y: 10.0 },
            Coord { x: 0.0, y: 0.0 },
            Coord { x: 10.0, y: 0.0 },
            Coord { x: 10.0, y: 10.0 },
        ]),
        vec![],
    )]);

    assert_eq!(
        plater_core::canonical_footprint_fingerprint(&first),
        plater_core::canonical_footprint_fingerprint(&second)
    );
}
