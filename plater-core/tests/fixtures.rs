use std::fs;
use std::io::Cursor;

use camino::{Utf8Path, Utf8PathBuf};
use stl_io::{Normal, Triangle, Vertex};

#[allow(dead_code)]
pub fn write_ascii_square_stl(path: &Utf8Path, size: f32) {
    let stl = format!(
        "solid square\n\
         facet normal 0 0 1\n outer loop\n vertex 0 0 0\n vertex {size} 0 0\n vertex {size} {size} 0\n endloop\n endfacet\n\
         facet normal 0 0 1\n outer loop\n vertex 0 0 0\n vertex {size} {size} 0\n vertex 0 {size} 0\n endloop\n endfacet\n\
         endsolid square\n"
    );
    fs::write(path, stl).unwrap();
}

#[allow(dead_code)]
pub fn write_ascii_rect_stl(path: &Utf8Path, width: f32, depth: f32, z: f32) {
    let stl = format!(
        "solid rect\n\
         facet normal 0 0 1\n outer loop\n vertex 0 0 {z}\n vertex {width} 0 {z}\n vertex {width} {depth} {z}\n endloop\n endfacet\n\
         facet normal 0 0 1\n outer loop\n vertex 0 0 {z}\n vertex {width} {depth} {z}\n vertex 0 {depth} {z}\n endloop\n endfacet\n\
         endsolid rect\n"
    );
    fs::write(path, stl).unwrap();
}

#[allow(dead_code)]
pub fn write_binary_square_stl(path: &Utf8Path, size: f32) {
    let triangles = [
        Triangle {
            normal: Normal::new([0.0, 0.0, 1.0]),
            vertices: [
                Vertex::new([0.0, 0.0, 0.0]),
                Vertex::new([size, 0.0, 0.0]),
                Vertex::new([size, size, 0.0]),
            ],
        },
        Triangle {
            normal: Normal::new([0.0, 0.0, 1.0]),
            vertices: [
                Vertex::new([0.0, 0.0, 0.0]),
                Vertex::new([size, size, 0.0]),
                Vertex::new([0.0, size, 0.0]),
            ],
        },
    ];
    let mut bytes = Cursor::new(Vec::new());
    stl_io::write_stl(&mut bytes, triangles.iter()).unwrap();
    fs::write(path, bytes.into_inner()).unwrap();
}

#[allow(dead_code)]
pub fn utf8_path(path: &std::path::Path) -> Utf8PathBuf {
    Utf8PathBuf::from_path_buf(path.to_path_buf()).unwrap()
}
