use geo::algorithm::unary_union;
use geo::algorithm::winding_order::WindingOrder;
use geo::{
    Area, BoundingRect, Coord, LineString, MultiPolygon, Polygon, Simplify, Validation, Winding,
};

use crate::{Footprint, Mesh, PackError, PackWarning, Triangle};

/// Positive clearance floor in millimeters. Exact contact is never feasible.
pub const GEOMETRY_CLEARANCE_EPSILON: f64 = 0.001;
/// Candidate coordinate quantization used for deterministic sorting and deduplication.
pub const CANDIDATE_QUANTIZATION_STEP: f64 = GEOMETRY_CLEARANCE_EPSILON / 4.0;
/// RDP simplification tolerance in millimeters for extracted footprints.
pub const FOOTPRINT_SIMPLIFICATION_TOLERANCE: f64 = 0.1;

const PROJECTED_AREA_EPSILON: f64 = 0.000_001;
const MICRO_HOLE_AREA_EPSILON: f64 =
    FOOTPRINT_SIMPLIFICATION_TOLERANCE * FOOTPRINT_SIMPLIFICATION_TOLERANCE;
const ARTIFACT_MAX_SPAN: f64 = FOOTPRINT_SIMPLIFICATION_TOLERANCE;

/// Result of footprint extraction, including non-fatal diagnostics.
#[derive(Debug, Clone, PartialEq)]
pub struct FootprintResult {
    /// Extracted topology-preserving occupied region.
    pub footprint: Footprint,
    /// Warnings emitted while extracting the footprint.
    pub warnings: Vec<PackWarning>,
}

/// Extracts a topology-preserving XY occupied region from a loaded mesh.
pub fn extract_footprint(part_name: &str, mesh: &Mesh) -> Result<FootprintResult, PackError> {
    let union_occupied = projected_triangle_union(&mesh.triangles);
    let cleaned_occupied = clean_union_artifacts(union_occupied);
    if cleaned_occupied.0.is_empty() {
        return Err(PackError::EmptyFootprint {
            part: part_name.to_owned(),
        });
    }

    let (occupied, simplification_tolerance) = simplify_occupied(&cleaned_occupied);
    let area = occupied.unsigned_area();
    if area <= PROJECTED_AREA_EPSILON {
        return Err(PackError::EmptyFootprint {
            part: part_name.to_owned(),
        });
    }

    let mut warnings = Vec::new();
    if occupied.0.len() > 1 {
        warnings.push(PackWarning::MultiIslandFootprint {
            part: part_name.to_owned(),
        });
    }

    Ok(FootprintResult {
        footprint: Footprint {
            canonical_fingerprint: canonical_footprint_fingerprint(&occupied),
            island_count: occupied.0.len(),
            occupied,
            area,
            simplification_tolerance,
        },
        warnings,
    })
}

fn simplify_occupied(occupied: &MultiPolygon<f64>) -> (MultiPolygon<f64>, f64) {
    if FOOTPRINT_SIMPLIFICATION_TOLERANCE <= 0.0 {
        return (occupied.clone(), 0.0);
    }

    let mut simplified = occupied.simplify(FOOTPRINT_SIMPLIFICATION_TOLERANCE);
    normalize_multipolygon_winding(&mut simplified);

    if &simplified == occupied {
        return (occupied.clone(), 0.0);
    }

    if simplified.0.is_empty()
        || !simplified.is_valid()
        || !topology_counts_match(occupied, &simplified)
        || simplified.unsigned_area() <= PROJECTED_AREA_EPSILON
    {
        (occupied.clone(), 0.0)
    } else {
        (simplified, FOOTPRINT_SIMPLIFICATION_TOLERANCE)
    }
}

fn topology_counts_match(left: &MultiPolygon<f64>, right: &MultiPolygon<f64>) -> bool {
    left.0.len() == right.0.len()
        && left
            .0
            .iter()
            .zip(&right.0)
            .all(|(left, right)| left.interiors().len() == right.interiors().len())
}

fn normalize_multipolygon_winding(shape: &mut MultiPolygon<f64>) {
    for polygon in &mut shape.0 {
        polygon
            .exterior_mut(|exterior| exterior.make_winding_order(WindingOrder::CounterClockwise));
        polygon.interiors_mut(|interiors| {
            for interior in interiors {
                interior.make_winding_order(WindingOrder::Clockwise);
            }
        });
    }
}

fn projected_triangle_union(triangles: &[Triangle]) -> MultiPolygon<f64> {
    let polygons: Vec<Polygon<f64>> = triangles
        .iter()
        .filter_map(|triangle| {
            let polygon = projected_triangle(triangle);
            (polygon.unsigned_area() > PROJECTED_AREA_EPSILON).then_some(polygon)
        })
        .collect();

    if polygons.is_empty() {
        MultiPolygon(vec![])
    } else {
        unary_union(&polygons)
    }
}

fn clean_union_artifacts(shape: MultiPolygon<f64>) -> MultiPolygon<f64> {
    MultiPolygon(
        shape
            .0
            .into_iter()
            .filter_map(clean_polygon_artifacts)
            .collect(),
    )
}

fn clean_polygon_artifacts(polygon: Polygon<f64>) -> Option<Polygon<f64>> {
    if is_micro_exterior_artifact(&polygon) {
        return None;
    }

    let (exterior, interiors) = polygon.into_inner();
    let cleaned = Polygon::new(
        exterior,
        interiors
            .into_iter()
            .filter(|interior| !is_micro_hole_artifact(interior))
            .collect(),
    );

    Some(cleaned)
}

fn is_micro_exterior_artifact(polygon: &Polygon<f64>) -> bool {
    polygon.unsigned_area() <= PROJECTED_AREA_EPSILON && ring_fits_artifact_span(polygon.exterior())
}

fn is_micro_hole_artifact(interior: &LineString<f64>) -> bool {
    let hole_area = Polygon::new(interior.clone(), vec![]).unsigned_area();
    hole_area <= MICRO_HOLE_AREA_EPSILON && ring_fits_artifact_span(interior)
}

fn ring_fits_artifact_span(ring: &LineString<f64>) -> bool {
    let Some(bounds) = ring.bounding_rect() else {
        return true;
    };

    bounds.width() <= ARTIFACT_MAX_SPAN && bounds.height() <= ARTIFACT_MAX_SPAN
}

fn projected_triangle(triangle: &Triangle) -> Polygon<f64> {
    let mut exterior = LineString::new(vec![
        Coord {
            x: triangle.vertices[0].x as f64,
            y: triangle.vertices[0].y as f64,
        },
        Coord {
            x: triangle.vertices[1].x as f64,
            y: triangle.vertices[1].y as f64,
        },
        Coord {
            x: triangle.vertices[2].x as f64,
            y: triangle.vertices[2].y as f64,
        },
        Coord {
            x: triangle.vertices[0].x as f64,
            y: triangle.vertices[0].y as f64,
        },
    ]);
    exterior.make_winding_order(WindingOrder::CounterClockwise);
    Polygon::new(exterior, vec![])
}

/// Returns a stable text fingerprint for normalized footprint geometry.
pub fn canonical_footprint_fingerprint(shape: &MultiPolygon<f64>) -> String {
    let mut polygons: Vec<String> = shape
        .0
        .iter()
        .map(|polygon| {
            let exterior = canonical_ring(polygon.exterior(), WindingOrder::CounterClockwise);
            let mut interiors: Vec<String> = polygon
                .interiors()
                .iter()
                .map(|ring| canonical_ring(ring, WindingOrder::Clockwise))
                .collect();
            interiors.sort();
            format!("E:{exterior}|I:{}", interiors.join(";"))
        })
        .collect();
    polygons.sort();
    polygons.join("\n")
}

fn canonical_ring(ring: &LineString<f64>, winding: WindingOrder) -> String {
    let mut ring = ring.clone();
    ring.make_winding_order(winding);
    let coords: Vec<String> = open_ring_coords(&ring)
        .into_iter()
        .map(format_coord)
        .collect();
    let start = (0..coords.len())
        .min_by(|left, right| compare_cyclic_coord_order(&coords, *left, *right))
        .unwrap_or(0);

    (0..coords.len())
        .map(|offset| coords[(start + offset) % coords.len()].clone())
        .collect::<Vec<_>>()
        .join(" ")
}

fn compare_cyclic_coord_order(
    coords: &[String],
    left_start: usize,
    right_start: usize,
) -> std::cmp::Ordering {
    (0..coords.len())
        .map(|offset| {
            coords[(left_start + offset) % coords.len()]
                .cmp(&coords[(right_start + offset) % coords.len()])
        })
        .find(|ordering| !ordering.is_eq())
        .unwrap_or(std::cmp::Ordering::Equal)
}

pub(crate) fn open_ring_coords(ring: &LineString<f64>) -> Vec<Coord<f64>> {
    let mut coords = ring.0.clone();
    if coords.len() > 1 && coords.first() == coords.last() {
        coords.pop();
    }
    coords
}

fn format_coord(coord: Coord<f64>) -> String {
    format!("{:.4},{:.4}", quantize(coord.x), quantize(coord.y))
}

pub(crate) fn quantize(value: f64) -> f64 {
    let quantized = (value / CANDIDATE_QUANTIZATION_STEP).round() * CANDIDATE_QUANTIZATION_STEP;
    if quantized == 0.0 { 0.0 } else { quantized }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wobbly_rectangle(width: f64, height: f64, segments_per_side: usize) -> Polygon<f64> {
        let mut coords = Vec::new();
        coords.push(Coord { x: 0.0, y: 0.0 });

        for index in 1..segments_per_side {
            coords.push(Coord {
                x: width * index as f64 / segments_per_side as f64,
                y: perpendicular_noise(index),
            });
        }
        coords.push(Coord { x: width, y: 0.0 });

        for index in 1..segments_per_side {
            coords.push(Coord {
                x: width + perpendicular_noise(index),
                y: height * index as f64 / segments_per_side as f64,
            });
        }
        coords.push(Coord {
            x: width,
            y: height,
        });

        for index in (1..segments_per_side).rev() {
            coords.push(Coord {
                x: width * index as f64 / segments_per_side as f64,
                y: height + perpendicular_noise(index),
            });
        }
        coords.push(Coord { x: 0.0, y: height });

        for index in (1..segments_per_side).rev() {
            coords.push(Coord {
                x: perpendicular_noise(index),
                y: height * index as f64 / segments_per_side as f64,
            });
        }
        coords.push(Coord { x: 0.0, y: 0.0 });

        Polygon::new(LineString::new(coords), vec![])
    }

    fn perpendicular_noise(index: usize) -> f64 {
        if index.is_multiple_of(2) { 0.03 } else { -0.03 }
    }

    #[test]
    fn simplification_ignores_zero_area_union_artifact_polygons() {
        let occupied = MultiPolygon(vec![
            wobbly_rectangle(40.0, 20.0, 80),
            Polygon::new(
                LineString::new(vec![
                    Coord { x: 4.0, y: 4.0 },
                    Coord {
                        x: 4.000_000_1,
                        y: 4.0,
                    },
                    Coord {
                        x: 4.000_000_2,
                        y: 4.0,
                    },
                    Coord { x: 4.0, y: 4.0 },
                ]),
                vec![],
            ),
        ]);

        let cleaned = clean_union_artifacts(occupied);
        let (simplified, tolerance) = simplify_occupied(&cleaned);

        assert_eq!(tolerance, FOOTPRINT_SIMPLIFICATION_TOLERANCE);
        assert_eq!(simplified.0.len(), 1);
        assert!(
            simplified.unsigned_area() > 790.0,
            "simplified area was {}",
            simplified.unsigned_area(),
        );
    }

    #[test]
    fn cleaning_preserves_long_degenerate_exterior_polygons() {
        let occupied = MultiPolygon(vec![
            wobbly_rectangle(40.0, 20.0, 80),
            Polygon::new(
                LineString::new(vec![
                    Coord { x: 100.0, y: 4.0 },
                    Coord { x: 120.0, y: 4.0 },
                    Coord { x: 140.0, y: 4.0 },
                    Coord { x: 100.0, y: 4.0 },
                ]),
                vec![],
            ),
        ]);

        let cleaned = clean_union_artifacts(occupied);

        assert_eq!(cleaned.0.len(), 2);
    }

    #[test]
    fn simplification_ignores_micro_hole_artifact_rings() {
        let exterior = wobbly_rectangle(40.0, 20.0, 80).into_inner().0;
        let micro_hole = LineString::new(vec![
            Coord { x: 10.0, y: 10.0 },
            Coord { x: 10.03, y: 10.0 },
            Coord { x: 10.03, y: 10.03 },
            Coord { x: 10.0, y: 10.03 },
            Coord { x: 10.0, y: 10.0 },
        ]);
        let real_hole = LineString::new(vec![
            Coord { x: 20.0, y: 8.0 },
            Coord { x: 24.0, y: 8.0 },
            Coord { x: 24.0, y: 12.0 },
            Coord { x: 20.0, y: 12.0 },
            Coord { x: 20.0, y: 8.0 },
        ]);
        let occupied = MultiPolygon(vec![Polygon::new(exterior, vec![micro_hole, real_hole])]);

        let cleaned = clean_union_artifacts(occupied);
        let (simplified, tolerance) = simplify_occupied(&cleaned);

        assert_eq!(tolerance, FOOTPRINT_SIMPLIFICATION_TOLERANCE);
        assert_eq!(simplified.0.len(), 1);
        assert_eq!(simplified.0[0].interiors().len(), 1);
        assert!(
            simplified.unsigned_area() < 790.0,
            "real hole was removed from area {}",
            simplified.unsigned_area(),
        );
    }
}
