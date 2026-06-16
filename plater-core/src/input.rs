use std::fs::File;
use std::io::BufReader;

use camino::Utf8Path;

use crate::{Mesh, PackError, Point3, Triangle};

/// Loads an STL file into the internal triangle mesh representation.
pub fn load_stl_mesh(path: &Utf8Path) -> Result<Mesh, PackError> {
    let file = File::open(path).map_err(|error| PackError::StlLoad {
        path: path.to_owned(),
        message: error.to_string(),
    })?;
    let mut reader = BufReader::new(file);
    let stl = stl_io::read_stl(&mut reader).map_err(|error| PackError::StlLoad {
        path: path.to_owned(),
        message: error.to_string(),
    })?;

    if stl.faces.is_empty() {
        return Err(PackError::EmptyMesh {
            path: path.to_owned(),
        });
    }

    let triangles = stl
        .faces
        .iter()
        .map(|face| Triangle {
            vertices: face.vertices.map(|index| {
                let vertex = stl.vertices[index];
                Point3 {
                    x: vertex[0],
                    y: vertex[1],
                    z: vertex[2],
                }
            }),
        })
        .collect();

    Ok(Mesh { triangles })
}
