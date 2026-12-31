//! What a library shows, and in what order.

use std::{cmp::Reverse, collections::BTreeMap};

use super::{Instance, InstanceId, InstancesSnapshot};
use crate::{GameVersions, GamesSnapshot};

/// How the library is sorted.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum LibrarySort {
    /// The one played last comes first.
    #[default]
    LastPlayed,
    Name,
    /// The one played the longest comes first.
    Playtime,
    /// The newest version of Minecraft comes first.
    Version,
}

impl LibrarySort {
    pub const ALL: [Self; 4] = [Self::LastPlayed, Self::Name, Self::Playtime, Self::Version];

    /// Its name in the settings file.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Name => "name",
            Self::LastPlayed => "last-played",
            Self::Playtime => "playtime",
            Self::Version => "version",
        }
    }

    /// The one that the settings file calls `name`.
    pub(crate) fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|it| it.name() == name)
    }
}

impl Instance {
    /// Its name if the player doesn't choose one.
    pub fn default_name(version_id: &str) -> String {
        format!("Minecraft {version_id}")
    }

    /// Whether its name, version or mod loader has `text` in it, in any case.
    pub fn matches(&self, text: &str) -> bool {
        let text = text.to_lowercase();
        let has = |it: &str| it.to_lowercase().contains(&text);
        let loader = self.loader_kind().map(|it| it.to_string());
        has(&self.name) || has(&self.version_id) || loader.is_some_and(|it| has(&it))
    }
}

impl InstancesSnapshot {
    /// The instance with this ID, if it's still there.
    pub fn get(&self, id: &InstanceId) -> Option<&Instance> {
        self.instances.iter().find(|it| it.id == *id)
    }

    /// The instance that was played last.
    pub fn last_played(&self) -> Option<&Instance> {
        let played = self.instances.iter().filter(|it| it.last_played.is_some());
        played.max_by_key(|it| it.last_played)
    }

    /// The ones that run come first, then the ones played last.
    pub fn recent(&self, games: &GamesSnapshot) -> Vec<&Instance> {
        let mut instances: Vec<_> = self.instances.iter().collect();
        instances.sort_by_key(|instance| {
            (
                Reverse(games.get(&instance.id).is_some()),
                Reverse(instance.last_played),
            )
        });
        instances
    }

    /// The ones that were played, the one played the longest first.
    pub fn most_played(&self) -> Vec<&Instance> {
        let played = self.instances.iter().filter(|it| !it.time_played.is_zero());
        let mut played: Vec<_> = played.collect();
        played.sort_by_key(|it| Reverse(it.time_played));
        played
    }

    /// The player's folders by their names, with how many instances are in each.
    pub fn folders(&self) -> BTreeMap<String, usize> {
        let mut folders = BTreeMap::new();
        for folder in self.instances.iter().filter_map(|it| it.group.clone()) {
            *folders.entry(folder).or_default() += 1;
        }
        folders
    }

    /// Every instance in the order of `sort`, where the versions of Minecraft need `versions`.
    pub fn sorted(&self, sort: LibrarySort, versions: Option<&GameVersions>) -> Vec<&Instance> {
        let versions = versions.map_or(&[][..], |it| &it.versions);
        let age = |version_id: &str| versions.iter().position(|it| it.id == version_id);
        let mut sorted: Vec<_> = self.instances.iter().collect();
        match sort {
            LibrarySort::Name => sorted.sort_by_cached_key(|it| it.name.to_lowercase()),
            LibrarySort::LastPlayed => sorted.sort_by_key(|it| Reverse(it.last_played)),
            LibrarySort::Playtime => sorted.sort_by_key(|it| Reverse(it.time_played)),
            // Unknown versions come last.
            LibrarySort::Version => {
                sorted.sort_by_cached_key(|it| age(&it.version_id).unwrap_or(usize::MAX));
            }
        }
        sorted
    }
}
