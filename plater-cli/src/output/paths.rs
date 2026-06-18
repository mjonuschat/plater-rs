//! Deterministic output path layout for generated 3MF files.

use camino::{Utf8Path, Utf8PathBuf};

/// Returns `output/<printer>/<set>.3mf`.
pub(crate) fn multi_bed_file(output_dir: &Utf8Path, printer: &str, set: &str) -> Utf8PathBuf {
    output_dir.join(printer).join(format!("{set}.3mf"))
}

/// Returns `output/<printer>/<set>`.
pub(crate) fn per_plate_dir(output_dir: &Utf8Path, printer: &str, set: &str) -> Utf8PathBuf {
    output_dir.join(printer).join(set)
}

/// Returns `output/<printer>/<set>/plate_NNN.3mf`.
pub(crate) fn per_plate_file(
    output_dir: &Utf8Path,
    printer: &str,
    set: &str,
    plate_index: usize,
) -> Utf8PathBuf {
    per_plate_dir(output_dir, printer, set).join(format!("plate_{plate_index:03}.3mf"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multi_bed_file_uses_printer_and_set_names() {
        assert_eq!(
            multi_bed_file(Utf8Path::new("output"), "lele", "frames"),
            Utf8PathBuf::from("output/lele/frames.3mf")
        );
    }

    #[test]
    fn per_plate_dir_uses_printer_and_set_names() {
        assert_eq!(
            per_plate_dir(Utf8Path::new("output"), "uku", "clips"),
            Utf8PathBuf::from("output/uku/clips")
        );
    }

    #[test]
    fn per_plate_file_uses_three_digit_plate_number() {
        assert_eq!(
            per_plate_file(Utf8Path::new("output"), "uku", "clips", 7),
            Utf8PathBuf::from("output/uku/clips/plate_007.3mf")
        );
    }
}
