//! What tests of several modules need.

use std::{fs, path::Path};

use futures::executor::block_on;
use tempfile::TempDir;

use crate::{Dir, Forb, ForbResult, GameSettings, Instance};

/// A Forb in a temporary folder, which is deleted once it's dropped.
pub(crate) fn forb() -> (TempDir, Forb) {
    let root = tempfile::tempdir().unwrap();
    let forb = Forb::new(Dir::at(root.path()).unwrap()).unwrap();
    (root, forb)
}

/// Adds an instance of 26.4.1 after `fill` got the path of its new `minecraft` folder.
pub(crate) fn add(
    forb: &Forb,
    name: &str,
    fill: impl FnOnce(&Path) -> ForbResult<()> + Send + 'static,
) -> Instance {
    let settings = GameSettings::default();
    block_on(
        forb.add_filled_instance(name, "26.4.1", None, &settings, |folder| {
            let to = folder.minecraft();
            fs::create_dir(&to)?;
            fill(&to)
        }),
    )
    .unwrap()
}

/// Writes a zip with `files`, by their names.
pub(crate) fn zip(path: &Path, files: &[(&str, &str)]) {
    use std::io::Write;

    let mut zip = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    for (name, text) in files {
        let options = zip::write::SimpleFileOptions::default();
        zip.start_file(*name, options).unwrap();
        zip.write_all(text.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
}
