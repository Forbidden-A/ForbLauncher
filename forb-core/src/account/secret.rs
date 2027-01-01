//! Text that must never be printed.

use serde::{Deserialize, Serialize};

/// A token or a password that can't be printed by accident.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub(crate) struct Secret(String);

impl Secret {
    /// Hides `text` from logs and errors.
    #[cfg(test)]
    pub(crate) fn new(text: impl Into<String>) -> Self {
        Self(text.into())
    }

    /// The secret itself, which must never be logged.
    pub(crate) fn expose(&self) -> &str {
        &self.0
    }
}
