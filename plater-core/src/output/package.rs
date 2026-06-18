use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Write as _};

use camino::Utf8Path;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

use crate::PackError;

pub(super) struct ZipTextEntry<'a> {
    pub(super) name: &'a str,
    pub(super) content: &'a str,
}

const CONTENT_TYPES: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
  <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
  <Default Extension="model" ContentType="application/vnd.ms-package.3dmanufacturing-3dmodel+xml"/>
</Types>
"#;

const RELATIONSHIPS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rel0" Type="http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel" Target="/3D/3dmodel.model"/>
</Relationships>
"#;

pub(super) fn write_model_archive(path: &Utf8Path, model: &str) -> Result<(), PackError> {
    write_model_archive_with_entries(path, model, &[])
}

pub(super) fn write_model_archive_with_entries(
    path: &Utf8Path,
    model: &str,
    extra_entries: &[ZipTextEntry<'_>],
) -> Result<(), PackError> {
    if let Some(parent) = path.parent()
        && !parent.as_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|error| output_write_error(path, error))?;
    }

    let file = create_output_file(path)?;
    let mut zip = ZipWriter::new(file);
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);

    write_zip_entry(
        &mut zip,
        path,
        "[Content_Types].xml",
        CONTENT_TYPES,
        options,
    )?;
    write_zip_entry(&mut zip, path, "_rels/.rels", RELATIONSHIPS, options)?;
    write_zip_entry(&mut zip, path, "3D/3dmodel.model", model, options)?;
    for entry in extra_entries {
        write_zip_entry(&mut zip, path, entry.name, entry.content, options)?;
    }
    zip.finish()
        .map_err(|error| output_write_error(path, error))?;

    Ok(())
}

fn create_output_file(path: &Utf8Path) -> Result<File, PackError> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|error| {
            if error.kind() == ErrorKind::AlreadyExists {
                PackError::OutputExists {
                    path: path.to_path_buf(),
                }
            } else {
                output_write_error(path, error)
            }
        })
}

fn write_zip_entry(
    zip: &mut ZipWriter<File>,
    path: &Utf8Path,
    name: &str,
    content: &str,
    options: SimpleFileOptions,
) -> Result<(), PackError> {
    zip.start_file(name, options)
        .map_err(|error| output_write_error(path, error))?;
    zip.write_all(content.as_bytes())
        .map_err(|error| output_write_error(path, error))
}

fn output_write_error(path: &Utf8Path, error: impl std::fmt::Display) -> PackError {
    output_write_message(path, error.to_string())
}

pub(super) fn output_write_message(path: &Utf8Path, message: String) -> PackError {
    PackError::OutputWrite {
        path: path.to_path_buf(),
        message,
    }
}
