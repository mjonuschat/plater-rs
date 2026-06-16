use geo::{Area, Coord, Distance, Euclidean, LineString, MultiPolygon, Point, Polygon};
use plater_core::{
    FOOTPRINT_SIMPLIFICATION_TOLERANCE, Mesh, PackWarning, Point3, Triangle, extract_footprint,
};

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

fn triangulated_wobbly_rectangle(width: f32, height: f32, segments_per_side: usize) -> Mesh {
    let mut boundary = Vec::new();
    boundary.push((0.0, 0.0));
    for index in 1..segments_per_side {
        let x = width * index as f32 / segments_per_side as f32;
        boundary.push((x, perpendicular_noise(index)));
    }
    boundary.push((width, 0.0));
    for index in 1..segments_per_side {
        let y = height * index as f32 / segments_per_side as f32;
        boundary.push((width + perpendicular_noise(index), y));
    }
    boundary.push((width, height));
    for index in (1..segments_per_side).rev() {
        let x = width * index as f32 / segments_per_side as f32;
        boundary.push((x, height + perpendicular_noise(index)));
    }
    boundary.push((0.0, height));
    for index in (1..segments_per_side).rev() {
        let y = height * index as f32 / segments_per_side as f32;
        boundary.push((perpendicular_noise(index), y));
    }

    let center = (width / 2.0, height / 2.0);
    let triangles = boundary
        .iter()
        .zip(boundary.iter().cycle().skip(1))
        .take(boundary.len())
        .map(|(left, right)| tri(center, *left, *right))
        .collect();
    Mesh { triangles }
}

fn perpendicular_noise(index: usize) -> f32 {
    if index.is_multiple_of(2) { 0.03 } else { -0.03 }
}

fn footprint_vertex_count(shape: &MultiPolygon<f64>) -> usize {
    shape
        .0
        .iter()
        .map(|polygon| {
            polygon.exterior().0.len()
                + polygon
                    .interiors()
                    .iter()
                    .map(|ring| ring.0.len())
                    .sum::<usize>()
        })
        .sum()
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
fn extraction_simplifies_subdivided_footprint_with_directed_tolerance_bound() {
    let mesh = triangulated_wobbly_rectangle(40.0, 20.0, 80);

    let result = extract_footprint("subdivided", &mesh).unwrap();

    assert_eq!(
        result.footprint.simplification_tolerance,
        FOOTPRINT_SIMPLIFICATION_TOLERANCE
    );
    assert!(
        footprint_vertex_count(&result.footprint.occupied) < 40,
        "simplified footprint still has {} vertices",
        footprint_vertex_count(&result.footprint.occupied)
    );
    assert!((result.footprint.area - result.footprint.occupied.unsigned_area()).abs() < 0.000_001);
    for triangle in &mesh.triangles {
        for vertex in triangle.vertices {
            let point = Point::new(vertex.x as f64, vertex.y as f64);
            let distance = Euclidean.distance(&point, &result.footprint.occupied);
            assert!(
                distance <= FOOTPRINT_SIMPLIFICATION_TOLERANCE + 0.000_001,
                "vertex {vertex:?} is {distance}mm from simplified footprint",
            );
        }
    }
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
