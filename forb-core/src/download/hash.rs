//! Hashes that prove a file is whole.

use std::{
    fmt,
    fs::File,
    io::{self, Read},
    path::Path,
};

use sha1::{Digest, Sha1};
use sha2::{Sha256, Sha512};

/// A hash as text, in lowercase hex.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hex(String);

impl Hex {
    /// The hash in `hex`, whose letters become lowercase, so that equal hashes are equal texts.
    fn new(hex: impl Into<String>) -> Self {
        let mut hex = hex.into();
        hex.make_ascii_lowercase();
        Self(hex)
    }
}

/// A file's hash, and how it was calculated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Hash {
    Sha1(Hex),
    Sha256(Hex),
    Sha512(Hex),
}

impl Hash {
    /// A SHA-1 hash from hex in upper or lower case.
    pub(crate) fn sha1(hex: impl Into<String>) -> Self {
        Self::Sha1(Hex::new(hex))
    }

    /// A SHA-256 hash from hex in upper or lower case.
    pub(crate) fn sha256(hex: impl Into<String>) -> Self {
        Self::Sha256(Hex::new(hex))
    }

    /// A SHA-512 hash from hex in upper or lower case.
    pub(crate) fn sha512(hex: impl Into<String>) -> Self {
        Self::Sha512(Hex::new(hex))
    }
}

impl fmt::Display for Hash {
    /// Writes the kind and the hash, e.g., "sha1:da39…".
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Sha1(hex) => write!(f, "sha1:{}", hex.0),
            Self::Sha256(hex) => write!(f, "sha256:{}", hex.0),
            Self::Sha512(hex) => write!(f, "sha512:{}", hex.0),
        }
    }
}

/// A hash that's still being calculated, piece by piece.
pub(super) enum Hasher {
    Sha1(Sha1),
    Sha256(Sha256),
    Sha512(Sha512),
}

impl Hasher {
    /// Starts a hash of the same kind as `expected`.
    pub(super) fn new(expected: &Hash) -> Self {
        match expected {
            Hash::Sha1(_) => Self::Sha1(Sha1::new()),
            Hash::Sha256(_) => Self::Sha256(Sha256::new()),
            Hash::Sha512(_) => Self::Sha512(Sha512::new()),
        }
    }

    /// Adds more bytes of the file.
    pub(super) fn update(&mut self, bytes: &[u8]) {
        match self {
            Self::Sha1(hasher) => hasher.update(bytes),
            Self::Sha256(hasher) => hasher.update(bytes),
            Self::Sha512(hasher) => hasher.update(bytes),
        }
    }

    /// The hash of everything that was added.
    pub(super) fn finish(self) -> Hash {
        match self {
            Self::Sha1(hasher) => Hash::sha1(hex::encode(hasher.finalize())),
            Self::Sha256(hasher) => Hash::sha256(hex::encode(hasher.finalize())),
            Self::Sha512(hasher) => Hash::sha512(hex::encode(hasher.finalize())),
        }
    }
}

/// The hash of the file at `path`, of the same kind as `expected`, blocking.
pub(crate) fn hash_of(path: &Path, expected: &Hash) -> io::Result<Hash> {
    let mut file = File::open(path)?;
    let mut hasher = Hasher::new(expected);
    let mut buffer = vec![0u8; 64 * 1024];

    loop {
        let length = file.read(&mut buffer)?;
        if length == 0 {
            break;
        }
        hasher.update(&buffer[..length]);
    }

    Ok(hasher.finish())
}

/// The SHA-1 of the file at `path` in lowercase hex, blocking.
pub(crate) fn sha1_of(path: &Path) -> io::Result<String> {
    let (Hash::Sha1(Hex(hex)) | Hash::Sha256(Hex(hex)) | Hash::Sha512(Hex(hex))) =
        hash_of(path, &Hash::sha1(""))?;
    Ok(hex)
}

#[cfg(test)]
mod test_hash {
    use super::Hash;

    #[test]
    fn case_is_ignored() {
        assert_eq!(Hash::sha1("AAF4C61D"), Hash::sha1("aaf4c61d"));
    }
}
