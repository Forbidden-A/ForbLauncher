//! Where Forb's window was, for the next start.

use std::{fs, path::PathBuf};

use serde::{Deserialize, Serialize};
use tracing::warn;

use crate::{Forb, ForbResult, write::write_safe};

/// How Forb's window looked last.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LastWindow {
    pub place: Option<WindowPlace>,
    pub tabs: Vec<LastTab>,
}

/// Where Forb's window was, and how big.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WindowPlace {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub is_maximized: bool,
    /// What the system calls the screen, if it says so.
    pub screen: Option<String>,
}

/// A tab that's still useful after a restart.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LastTab {
    /// The ID of its instance.
    pub instance: String,
    /// Whether it's the one of the instance's server.
    pub is_server: bool,
}

impl Forb {
    /// How the window looked last, or nothing if that isn't known, blocking.
    pub fn last_window(&self) -> LastWindow {
        let bytes = fs::read(self.last_window_file()).unwrap_or_default();
        serde_json::from_slice(&bytes).unwrap_or_default()
    }

    /// Remembers how the window looks, which nothing depends on.
    pub async fn save_last_window(&self, window: &LastWindow) {
        if let Err(error) = self.write_last_window(window).await {
            warn!("can't remember the window: {error}");
        }
    }

    /// Writes the file, failing if that isn't possible.
    async fn write_last_window(&self, window: &LastWindow) -> ForbResult<()> {
        let bytes = serde_json::to_vec(window)?;
        write_safe(&self.inner.dir, &self.last_window_file(), bytes).await
    }

    /// Where the window's place is saved.
    fn last_window_file(&self) -> PathBuf {
        self.inner.dir.cache().join("window.json")
    }
}

#[cfg(test)]
mod test_last_window {
    use std::fs;

    use futures::executor::block_on;
    use tempfile::TempDir;

    use super::{LastTab, LastWindow, WindowPlace};
    use crate::{Dir, Forb};

    #[test]
    fn remembers_the_window() {
        let root = TempDir::new().unwrap();
        let forb = Forb::new(Dir::at(root.path().join("forb")).unwrap()).unwrap();
        assert_eq!(forb.last_window(), LastWindow::default());
        let window = LastWindow {
            place: Some(WindowPlace {
                x: -20.5,
                y: 40.,
                width: 900.,
                height: 600.,
                is_maximized: true,
                screen: None,
            }),
            tabs: vec![LastTab {
                instance: "a".into(),
                is_server: false,
            }],
        };
        block_on(forb.save_last_window(&window));
        assert_eq!(forb.last_window(), window);
        fs::write(forb.last_window_file(), "{\"tabs\": 3}").unwrap();
        assert_eq!(forb.last_window(), LastWindow::default());
    }
}
