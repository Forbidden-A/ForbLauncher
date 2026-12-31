//! Minecraft's own format for data, compressed or not.

use std::{
    fs::File,
    io::{self, Read, Write},
    path::Path,
};

use fastnbt::Value;
use flate2::{Compression, read::GzDecoder, write::GzEncoder};

use crate::ForbResult;

/// The files that Forb reads have at most a few MB.
const MAX_BYTES: u64 = 256 * 1024 * 1024;
const GZIP: [u8; 2] = [0x1f, 0x8b];

/// The error for data that isn't in the format.
fn broken(error: fastnbt::error::Error) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error.to_string())
}

/// Reads a file that can be compressed, blocking.
pub(super) fn read(path: &Path) -> io::Result<Value> {
    let mut bytes = Vec::new();
    File::open(path)?.take(MAX_BYTES).read_to_end(&mut bytes)?;
    if bytes.starts_with(&GZIP) {
        let mut plain = Vec::new();
        let decoder = GzDecoder::new(bytes.as_slice());
        decoder.take(MAX_BYTES).read_to_end(&mut plain)?;
        bytes = plain;
    }
    fastnbt::from_bytes(&bytes).map_err(broken)
}

/// Replaces the file in one step, blocking.
pub(super) fn write(path: &Path, value: &Value, compressed: bool) -> ForbResult<()> {
    let bytes = fastnbt::to_bytes(value).map_err(broken)?;
    let folder = path.parent().unwrap_or(path);
    let mut staged = tempfile::NamedTempFile::new_in(folder)?;
    if compressed {
        let mut encoder = GzEncoder::new(staged.as_file_mut(), Compression::default());
        encoder.write_all(&bytes)?;
        encoder.finish()?;
    } else {
        staged.write_all(&bytes)?;
    }
    staged.as_file().sync_all()?;
    staged.persist(path).map_err(|it| it.error)?;
    Ok(())
}

/// What's called `name` in a compound.
pub(super) fn get<'a>(value: &'a Value, name: &str) -> Option<&'a Value> {
    match value {
        Value::Compound(values) => values.get(name),
        _ => None,
    }
}

/// The first value called `name`, however deep it is.
pub(super) fn find<'a>(value: &'a Value, name: &str) -> Option<&'a Value> {
    let Value::Compound(values) = value else {
        return None;
    };
    let found = values.get(name);
    found.or_else(|| values.values().find_map(|it| find(it, name)))
}

/// The text in `value`, if it's one.
pub(super) fn text(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        _ => None,
    }
}

/// The number in `value`, whatever its size is.
pub(super) fn number(value: &Value) -> Option<i64> {
    match value {
        Value::Byte(it) => Some((*it).into()),
        Value::Short(it) => Some((*it).into()),
        Value::Int(it) => Some((*it).into()),
        Value::Long(it) => Some(*it),
        _ => None,
    }
}
