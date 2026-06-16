mod fixtures;

use plater_core::{PackError, load_stl_mesh};
use tempfile::tempdir;

#[test]
fn loads_ascii_stl_into_internal_mesh() {
    let temp = tempdir().unwrap();
    let path = fixtures::utf8_path(&temp.path().join("square.stl"));
    fixtures::write_ascii_square_stl(&path, 10.0);

    let mesh = load_stl_mesh(&path).unwrap();

    assert_eq!(mesh.triangles.len(), 2);
    assert_eq!(mesh.triangles[0].vertices[1].x, 10.0);
}

#[test]
fn loads_binary_stl_into_internal_mesh() {
    let temp = tempdir().unwrap();
    let path = fixtures::utf8_path(&temp.path().join("square-binary.stl"));
    fixtures::write_binary_square_stl(&path, 12.0);

    let mesh = load_stl_mesh(&path).unwrap();

    assert_eq!(mesh.triangles.len(), 2);
    assert_eq!(mesh.triangles[0].vertices[1].x, 12.0);
}

#[test]
fn rejects_empty_mesh() {
    let temp = tempdir().unwrap();
    let path = fixtures::utf8_path(&temp.path().join("empty.stl"));
    std::fs::write(&path, "solid empty\nendsolid empty\n").unwrap();

    let error = load_stl_mesh(&path).unwrap_err();

    assert!(matches!(error, PackError::EmptyMesh { .. }));
}

#[test]
fn rejects_invalid_stl() {
    let temp = tempdir().unwrap();
    let path = fixtures::utf8_path(&temp.path().join("invalid.stl"));
    std::fs::write(&path, b"not an stl").unwrap();

    let error = load_stl_mesh(&path).unwrap_err();

    assert!(matches!(error, PackError::StlLoad { .. }));
}
