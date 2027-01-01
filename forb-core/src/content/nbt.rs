//! Minecraft's own format for data, compressed or not.

use std::{
    fs::File,
    io::{self, Read, Write},
    path::Path,
};

use fastnbt::Value;
use flate2::{Compression, read::GzDecoder, write::GzEncoder};

use crate::{ForbResult, write::replace};

/// The rest of a file isn't read, though real ones are much smaller.
const MAX_BYTES: u64 = 256 * 1024 * 1024;
/// How compressed files start.
const GZIP: [u8; 2] = [0x1f, 0x8b];

/// The error for data that isn't in the format.
fn broken(error: fastnbt::error::Error) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error.to_string())
}

/// Reads a file, compressed or not, blocking.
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

/// Writes `value` to a file in one step, blocking.
pub(super) fn write(path: &Path, value: &Value, compressed: bool) -> ForbResult<()> {
    let mut bytes = fastnbt::to_bytes(value).map_err(broken)?;
    if compressed {
        let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(&bytes)?;
        bytes = encoder.finish()?;
    }
    Ok(replace(path, &bytes)?)
}

/// The value called `name` in `value`, or `None` if it's missing or `value` isn't a compound.
pub(super) fn get<'a>(value: &'a Value, name: &str) -> Option<&'a Value> {
    match value {
        Value::Compound(values) => values.get(name),
        _ => None,
    }
}

/// A value called `name` in `value`, or else in one of the compounds inside of it.
pub(super) fn find<'a>(value: &'a Value, name: &str) -> Option<&'a Value> {
    let Value::Compound(values) = value else {
        return None;
    };
    let direct = values.get(name);
    direct.or_else(|| values.values().find_map(|it| find(it, name)))
}

/// The text in `value`, or `None` if it's something else.
pub(super) fn text(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        _ => None,
    }
}

/// The whole number in `value`, whatever its size is, or `None` if it's something else.
pub(super) fn number(value: &Value) -> Option<i64> {
    match value {
        Value::Byte(it) => Some((*it).into()),
        Value::Short(it) => Some((*it).into()),
        Value::Int(it) => Some((*it).into()),
        Value::Long(it) => Some(*it),
        _ => None,
    }
}
