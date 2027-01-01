//! Finds the mod that causes a problem: the player starts the game several times, each
//! time with other mods, and says whether the problem is still there.

mod folder;
mod search;
#[cfg(test)]
mod test_problem_search;

use std::collections::HashSet;

use tracing::{info, warn};

use super::{NamedMod, read_mods};
use crate::{Forb, ForbError, ForbResult, Instance, InstanceId, game::GameFolder};
use folder::SearchFolder;
use search::{Search, halves, sorted};

/// Where a search for the mod that causes a problem is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProblemSearch {
    /// The player has to start the game, then `answer_problem_search`.
    Try {
        /// Whether the game was started and the player can know the answer.
        started: bool,
        /// How many mods are switched on for this start.
        on: usize,
        /// How many mods are part of the search.
        of: usize,
        /// About how many starts it takes, with this one.
        starts_left: usize,
    },
    /// The problem needs all of these together.
    Found(Vec<BadMod>),
    /// The problem is there without any mod.
    NoMod,
}

impl ProblemSearch {
    /// About how many starts it takes to find one mod out of `count`.
    pub fn starts_for(count: usize) -> usize {
        // It could also be none of them, and the last start makes sure.
        halves(count + 1) + 1
    }
}

/// A mod that causes a problem.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BadMod {
    pub known_as: NamedMod,
    /// The names of the mods that don't work without it.
    pub needed_by: Vec<String>,
}

/// Where the search in an instance is, or `None` if there's none or it can't be read, blocking.
pub(crate) fn problem_search(game: &GameFolder) -> Option<ProblemSearch> {
    match SearchFolder::of(game).load() {
        Ok(search) => search.map(|it| it.state()),
        Err(error) => {
            warn!("can't read a search: {error}");
            None
        }
    }
}

impl GameFolder {
    /// Fails while a search needs the mods as they are, blocking.
    pub(crate) fn ensure_no_search(&self) -> ForbResult<()> {
        if self.is_searching() {
            return Err(ForbError::SearchRunning);
        }
        Ok(())
    }

    /// Notes that the player starts the game to answer a search, if there's one, blocking.
    pub(crate) fn note_try(&self) -> ForbResult<()> {
        let folder = SearchFolder::of(self);
        if let Some(mut search) = folder.load()? {
            search.started = true;
            folder.save(&search)?;
        }
        Ok(())
    }

    /// Whether a search for a mod is going on, blocking.
    pub(crate) fn is_searching(&self) -> bool {
        SearchFolder::of(self).file().exists()
    }
}

impl Forb {
    /// The instance `id` and its folder, failing while a search needs its mods as they are.
    pub(crate) async fn instance_to_change(
        &self,
        id: &InstanceId,
    ) -> ForbResult<(Instance, GameFolder)> {
        let instance = self.find_instance(id).await?;
        let folder = instance.game_folder();
        self.ensure_no_search(&folder).await?;
        Ok((instance, folder))
    }

    /// Like `GameFolder::ensure_no_search`, without blocking.
    pub(crate) async fn ensure_no_search(&self, game: &GameFolder) -> ForbResult<()> {
        let game = game.clone();
        blocking::unblock(move || game.ensure_no_search()).await
    }

    /// Starts to look for the mod that causes a problem, with copies of the worlds and
    /// settings until `end_problem_search`.
    pub async fn start_problem_search(&self, id: &InstanceId) -> ForbResult<()> {
        let instance = self.find_instance(id).await?;
        let game = instance.game_folder();
        let forb = self.clone();
        blocking::unblock(move || {
            game.while_unused(|| {
                let mods_folder = game.minecraft().join("mods");
                let mods = read_mods(&mods_folder, &forb.inner.mods, &instance)?;
                let search = Search::new(sorted(&mods));
                if search.mods.is_empty() {
                    return Err(ForbError::NoModsToSearch);
                }

                let folder = SearchFolder::of(&game);
                folder.create(&search)?;
                folder.protect()?;
                folder.switch(&search, &search.on())
            })
        })
        .await?;
        info!("looking for the mod that causes a problem in '{id}'");
        self.refresh_instances().await
    }

    /// Says whether the problem was there in the last game and switches the mods for the
    /// next one, if the game was started for the search, failing while a game runs.
    pub async fn answer_problem_search(
        &self,
        id: &InstanceId,
        still_there: bool,
    ) -> ForbResult<()> {
        let game = self.find_instance(id).await?.game_folder();
        let answered = blocking::unblock({
            let game = game.clone();
            move || {
                game.while_no_game(|| {
                    let folder = SearchFolder::of(&game);
                    let Some(mut search) = folder.load()?.filter(|it| it.started) else {
                        return Ok(());
                    };
                    folder.protect()?;
                    search.answer(still_there);
                    folder.switch(&search, &search.on())?;
                    folder.save(&search)
                })
            }
        });
        answered.await?;
        self.refresh_instances().await
    }

    /// Ends a search and puts everything back, except for the mods in `off` and the ones
    /// that need them.
    pub async fn end_problem_search(&self, id: &InstanceId, off: &[String]) -> ForbResult<()> {
        let game = self.find_instance(id).await?.game_folder();
        let off = off.to_vec();
        blocking::unblock(move || {
            game.while_no_game(|| {
                let folder = SearchFolder::of(&game);
                let Some(search) = folder.load()? else {
                    return Ok(());
                };
                let mut on: HashSet<_> = (0..search.mods.len()).collect();
                for (place, it) in search.mods.iter().enumerate() {
                    if off.contains(&it.known_as.file) {
                        on.remove(&place);
                        for needing in search.needing(place) {
                            on.remove(&needing);
                        }
                    }
                }
                folder.switch(&search, &on)?;
                folder.put_back()?;
                folder.remove()
            })
        })
        .await?;
        info!("the search in '{id}' is over");
        self.refresh_instances().await
    }
}
