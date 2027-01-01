//! Zips that Forb writes and unpacks.

use std::{
    fs::{self, File},
    io::{self, BufReader, Read, Seek, Write},
    path::{Path, PathBuf},
};

use serde_json::Value;
use tempfile::NamedTempFile;
use zip::{CompressionMethod, ZipArchive, ZipWriter, result::ZipError, write::SimpleFileOptions};

use crate::{ForbError, ForbResult, dir::inside, system};

/// How much to leave free on the disk, in bytes.
const SPARE_SPACE: u64 = 256 * 1024 * 1024;

/// The endings of files that are compressed already.
const PACKED: [&str; 8] = [
    ".jar",
    ".zip",
    ".png",
    ".jpg",
    ".ogg",
    ".disabled",
    ".mca",
    ".dat",
];

/// How much fits next to `path`, which doesn't have to be there yet, blocking.
fn free_space(path: &Path) -> Option<u64> {
    let there = path.ancestors().find(|it| it.is_dir())?;
    system::free_space(there).ok().flatten()
}

/// A zip on the disk.
pub(crate) type ZipFile = ZipArchive<BufReader<File>>;

/// Reads the list of files in `zip`, blocking.
pub(crate) fn read_zip(zip: File) -> Result<ZipFile, ZipError> {
    // Otherwise the system is asked for every few bytes.
    ZipArchive::new(BufReader::new(zip))
}

/// Unpacks a zip into `to`, blocking.
pub(crate) fn unzip(zip: &Path, to: &Path) -> ForbResult<()> {
    unzip_some(zip, to, |name| Some(name))
}

/// Unpacks the files that `place` has a path in `to` for, blocking.
pub(crate) fn unzip_some(
    zip: &Path,
    to: &Path,
    place: impl Fn(&str) -> Option<&str>,
) -> ForbResult<()> {
    let broken = |error: ZipError| ForbError::BrokenPack(error.to_string());
    let mut archive = read_zip(File::open(zip)?).map_err(broken)?;
    let mut size = 0_u64;
    for index in 0..archive.len() {
        let file = archive.by_index_raw(index).map_err(broken)?;
        let name = file.name().map_err(broken)?.replace('\\', "/");
        if place(&name).is_some() {
            size = size.saturating_add(file.size());
        }
    }
    // Small files can become huge ones.
    if free_space(to).is_some_and(|free| size > free.saturating_sub(SPARE_SPACE)) {
        return Err(io::Error::from(io::ErrorKind::StorageFull).into());
    }
    for index in 0..archive.len() {
        let mut file = archive.by_index(index).map_err(broken)?;
        // Links could point anywhere.
        if !file.is_file() || file.is_symlink() {
            continue;
        }
        let name = file.name().map_err(broken)?.replace('\\', "/");
        let Some(path) = place(&name) else {
            continue;
        };
        let dest = inside(to, path)?;
        fs::create_dir_all(dest.parent().unwrap_or(to))?;
        let said = file.size();
        let written = io::copy(&mut (&mut file).take(said + 1), &mut File::create(dest)?)?;
        if written > said {
            return Err(ForbError::BrokenPack(format!(
                "'{name}' is bigger than it says"
            )));
        }
    }
    Ok(())
}

/// A zip that only takes its place once it's whole.
pub(crate) struct Archive {
    writer: ZipWriter<NamedTempFile>,
    to: PathBuf,
}

impl Archive {
    /// A new zip that ends up at `to`.
    pub(crate) fn new(to: &Path) -> ForbResult<Self> {
        let folder = to.parent().unwrap_or(to);
        let file = NamedTempFile::new_in(folder)?;
        Ok(Self {
            writer: ZipWriter::new(file),
            to: to.to_path_buf(),
        })
    }

    /// Starts a file in the zip, compressed unless its kind already is.
    fn start(&mut self, name: &str, size: u64) -> ForbResult<()> {
        let method = if PACKED.iter().any(|it| name.ends_with(it)) {
            CompressionMethod::Stored
        } else {
            CompressionMethod::Deflated
        };
        let options = SimpleFileOptions::default()
            .compression_method(method)
            .large_file(size > u32::MAX.into());
        self.writer.start_file(name, options).map_err(failed)
    }

    /// Adds a file with `text`.
    pub(crate) fn text(&mut self, name: &str, text: &str) -> ForbResult<()> {
        self.bytes(name, text.as_bytes())
    }

    /// Adds a file with `bytes`.
    pub(crate) fn bytes(&mut self, name: &str, bytes: &[u8]) -> ForbResult<()> {
        self.start(name, bytes.len() as u64)?;
        Ok(self.writer.write_all(bytes)?)
    }

    /// Adds a file with `value` as JSON.
    pub(crate) fn json(&mut self, name: &str, value: &Value) -> ForbResult<()> {
        self.text(name, &serde_json::to_string_pretty(value)?)
    }

    /// Adds a copy of the file at `path`.
    pub(crate) fn file(&mut self, name: &str, path: &Path) -> ForbResult<()> {
        let mut file = File::open(path)?;
        self.start(name, file.metadata()?.len())?;
        io::copy(&mut file, &mut self.writer)?;
        Ok(())
    }

    /// Finishes the zip and moves it into its place.
    pub(crate) fn finish(self) -> ForbResult<()> {
        let mut file = self.writer.finish().map_err(failed)?;
        file.rewind()?;
        file.as_file().sync_all()?;
        file.persist(&self.to).map_err(|it| it.error)?;
        Ok(())
    }
}

/// The error for a zip that can't be written.
fn failed(error: ZipError) -> ForbError {
    io::Error::other(error).into()
}
