use crate::{Mesh, ModelTransform, PackError, Point3, Triangle};

/// Applies v0.3 model preprocessing to a mesh before footprint extraction.
///
/// The transform order is uniform scale, Z-axis model rotation around source
/// origin, then Z normalization so the transformed minimum Z sits on the bed
/// plane. X/Y are intentionally not normalized because the placement and writer
/// already compensate for arbitrary XY footprint minima.
#[allow(dead_code)]
pub(crate) fn apply_model_transform(
    part: &str,
    mesh: &Mesh,
    transform: ModelTransform,
) -> Result<Mesh, PackError> {
    if transform.scale_percent == 0 {
        return invalid_transform(part, "scale_percent must be greater than zero");
    }

    let scale = f64::from(transform.scale_percent) / 100.0;
    let (sin, cos) = rotation_sin_cos(transform.model_rotation_degrees);

    let mut triangles = Vec::with_capacity(mesh.triangles.len());
    let mut min_z = f64::INFINITY;

    for triangle in &mesh.triangles {
        let mut vertices = [Point3 {
            x: 0.0,
            y: 0.0,
            z: 0.0,
        }; 3];

        for (target, source) in vertices.iter_mut().zip(triangle.vertices) {
            let scaled_x = f64::from(source.x) * scale;
            let scaled_y = f64::from(source.y) * scale;
            let scaled_z = f64::from(source.z) * scale;
            let x = scaled_x * cos - scaled_y * sin;
            let y = scaled_x * sin + scaled_y * cos;
            let z = scaled_z;
            if !x.is_finite() || !y.is_finite() || !z.is_finite() {
                return invalid_transform(part, "transformed coordinate is not finite");
            }
            min_z = min_z.min(z);
            *target = Point3 {
                x: checked_f32(part, x)?,
                y: checked_f32(part, y)?,
                z: checked_f32(part, z)?,
            };
        }

        triangles.push(Triangle { vertices });
    }

    if !min_z.is_finite() {
        return invalid_transform(part, "mesh has no vertices to transform");
    }

    for triangle in &mut triangles {
        for vertex in &mut triangle.vertices {
            let normalized_z = f64::from(vertex.z) - min_z;
            vertex.z = checked_f32(part, normalized_z)?;
        }
    }

    Ok(Mesh { triangles })
}

fn checked_f32(part: &str, value: f64) -> Result<f32, PackError> {
    let converted = value as f32;
    if converted.is_finite() {
        Ok(converted)
    } else {
        invalid_transform(part, "transformed coordinate is outside f32 range")
    }
}

fn rotation_sin_cos(degrees: u16) -> (f64, f64) {
    match degrees % 360 {
        0 => (0.0, 1.0),
        90 => (1.0, 0.0),
        180 => (0.0, -1.0),
        270 => (-1.0, 0.0),
        normalized => f64::from(normalized).to_radians().sin_cos(),
    }
}

fn invalid_transform<T>(part: &str, message: &str) -> Result<T, PackError> {
    Err(PackError::InvalidTransform {
        part: part.to_owned(),
        message: message.to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Mesh, ModelTransform, Point3, Triangle};

    fn single_triangle_mesh() -> Mesh {
        Mesh {
            triangles: vec![Triangle {
                vertices: [
                    Point3 {
                        x: 1.0,
                        y: 0.0,
                        z: 5.0,
                    },
                    Point3 {
                        x: 3.0,
                        y: 0.0,
                        z: 7.0,
                    },
                    Point3 {
                        x: 1.0,
                        y: 2.0,
                        z: 9.0,
                    },
                ],
            }],
        }
    }

    #[test]
    fn transform_scales_rotates_around_z_and_normalizes_z() {
        let mesh = single_triangle_mesh();
        let transformed = apply_model_transform(
            "triangle",
            &mesh,
            ModelTransform {
                model_rotation_degrees: 90,
                scale_percent: 50,
            },
        )
        .unwrap();

        let vertices = transformed.triangles[0].vertices;
        assert_close(vertices[0].x, 0.0);
        assert_close(vertices[0].y, 0.5);
        assert_close(vertices[0].z, 0.0);
        assert_close(vertices[1].x, 0.0);
        assert_close(vertices[1].y, 1.5);
        assert_close(vertices[1].z, 1.0);
        assert_close(vertices[2].x, -1.0);
        assert_close(vertices[2].y, 0.5);
        assert_close(vertices[2].z, 2.0);
    }

    #[test]
    fn identity_transform_still_normalizes_z() {
        let mesh = single_triangle_mesh();
        let transformed =
            apply_model_transform("triangle", &mesh, ModelTransform::default()).unwrap();

        let vertices = transformed.triangles[0].vertices;
        assert_close(vertices[0].x, 1.0);
        assert_close(vertices[0].y, 0.0);
        assert_close(vertices[0].z, 0.0);
        assert_close(vertices[1].z, 2.0);
        assert_close(vertices[2].z, 4.0);
    }

    #[test]
    fn zero_scale_is_rejected_even_if_caller_constructs_it() {
        let mesh = single_triangle_mesh();
        let error = apply_model_transform(
            "triangle",
            &mesh,
            ModelTransform {
                model_rotation_degrees: 0,
                scale_percent: 0,
            },
        )
        .unwrap_err();

        assert!(error.to_string().contains("model transform is invalid"));
        assert!(error.to_string().contains("scale_percent"));
    }

    fn assert_close(actual: f32, expected: f32) {
        assert!(
            (actual - expected).abs() < 0.000_01,
            "actual={actual} expected={expected}"
        );
    }
}
