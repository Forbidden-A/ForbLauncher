//! The files of a search, and the copies that the game gets meanwhile.

use std::{collections::HashSet, fs, path::PathBuf};

use tracing::warn;

use super::{
    super::switch,
    search::{SEARCH_VERSION, Search},
};
use crate::{
    ForbError, ForbResult,
    game::{GameFolder, copy_with_links},
    if_there::IfThere,
    trash::move_to_trash,
    write::replace,
};

/// What a game without some of its mods can damage.
const PROTECTED: [&str; 6] = [
    "config",
    "options.txt",
    "optionsof.txt",
    "optionsshaders.txt",
    "saves",
    "servers.dat",
];

/// Where something is that a search protects.
struct Places {
    /// The copy that the game gets.
    copy: PathBuf,
    /// Where the game looks for it.
    here: PathBuf,
    /// The player's own one during the search.
    kept: PathBuf,
}

/// The folder of a search in an instance.
pub(super) struct SearchFolder {
    folder: PathBuf,
    minecraft: PathBuf,
}

impl SearchFolder {
    /// The folder of a search in `game`, which doesn't have to exist.
    pub(super) fn of(game: &GameFolder) -> Self {
        Self {
            folder: game.problem_search(),
            minecraft: game.minecraft(),
        }
    }

    /// Where the state of the search is saved.
    pub(super) fn file(&self) -> PathBuf {
        self.folder.join("search.json")
    }

    /// Copies for the game to use, before they're in their place.
    pub(super) fn copies(&self) -> PathBuf {
        self.folder.join("copies")
    }

    /// The player's own files, until the search ends.
    fn kept(&self) -> PathBuf {
        self.folder.join("kept")
    }

    /// Reads the saved search, or returns `None` if there's none, blocking.
    pub(super) fn load(&self) -> ForbResult<Option<Search>> {
        let Some(bytes) = fs::read(self.file()).if_there()? else {
            return Ok(None);
        };
        let search: Search = serde_json::from_slice(&bytes)?;
        if search.version > SEARCH_VERSION {
            return Err(ForbError::TooNew("search.json".into()));
        }
        Ok(Some(search))
    }

    /// Saves the state of the search, blocking.
    pub(super) fn save(&self, search: &Search) -> ForbResult<()> {
        Ok(replace(&self.file(), &serde_json::to_vec_pretty(search)?)?)
    }

    /// Creates the folder in one step, with copies of everything that's protected, blocking.
    pub(super) fn create(&self, search: &Search) -> ForbResult<()> {
        let parent = self.folder.parent().unwrap_or(&self.folder);
        let staged = tempfile::Builder::new()
            .prefix(".problem-search.")
            .tempdir_in(parent)?;
        let new_folder = Self {
            folder: staged.path().to_path_buf(),
            minecraft: self.minecraft.clone(),
        };
        fs::create_dir(new_folder.copies())?;
        fs::create_dir(new_folder.kept())?;
        for name in PROTECTED {
            let (from, to) = (self.minecraft.join(name), new_folder.copies().join(name));
            // Links lead to what other instances use too.
            if from.is_dir() {
                copy_with_links(&from, &to)?;
            } else if from.is_file() {
                fs::copy(&from, &to)?;
            }
        }
        new_folder.save(search)?;
        fs::rename(staged.keep(), &self.folder)?;
        Ok(())
    }

    /// Where the protected file or folder `name` can be.
    fn places(&self, name: &str) -> Places {
        Places {
            copy: self.copies().join(name),
            here: self.minecraft.join(name),
            kept: self.kept().join(name),
        }
    }

    /// Puts the copies in the place of the player's files, or carries on where that
    /// stopped, blocking.
    pub(super) fn protect(&self) -> ForbResult<()> {
        for name in PROTECTED {
            let Places { copy, here, kept } = self.places(name);
            if !copy.exists() {
                continue;
            }
            if fs::symlink_metadata(&kept).is_err() {
                fs::rename(&here, &kept)?;
            }
            fs::rename(copy, here)?;
        }
        Ok(())
    }

    /// Puts the player's files back, leaving what the game did with the copies in the
    /// folder, blocking.
    pub(super) fn put_back(&self) -> ForbResult<()> {
        for name in PROTECTED {
            let Places { copy, here, kept } = self.places(name);
            if fs::symlink_metadata(&kept).is_err() {
                continue;
            }
            if here.exists() && !copy.exists() {
                fs::rename(&here, copy)?;
            }
            fs::rename(kept, here)?;
        }
        Ok(())
    }

    /// Switches exactly the mods at the places `on` on, skipping the ones that are gone,
    /// blocking.
    pub(super) fn switch(&self, search: &Search, on: &HashSet<usize>) -> ForbResult<()> {
        for (place, it) in search.mods.iter().enumerate() {
            switch(&self.minecraft, &it.known_as.path(), on.contains(&place))?;
        }
        Ok(())
    }

    /// Ends the search and moves the copies to the Trash, or deletes them if the system has
    /// none, blocking.
    pub(super) fn remove(&self) -> ForbResult<()> {
        fs::remove_file(self.file())?;
        match move_to_trash(&self.folder) {
            Err(ForbError::UnsupportedOs) => Ok(fs::remove_dir_all(&self.folder)?),
            Err(error) => {
                warn!("the copies of a search stay there: {error}");
                Ok(())
            }
            Ok(_) => Ok(()),
        }
    }
}
