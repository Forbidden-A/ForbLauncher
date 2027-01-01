//! The versions of Minecraft that the player can choose from.

use crate::{Forb, ForbResult, mojang::VersionManifestItem};
use std::cmp::Reverse;

pub use crate::mojang::models::VersionKind;

/// The index of the first stable one of `versions`, or of the first one if none is stable.
pub(crate) fn best_place<T>(versions: &[T], is_stable: impl Fn(&T) -> bool) -> Option<usize> {
    let stable = versions.iter().position(is_stable);
    stable.or((!versions.is_empty()).then_some(0))
}

/// A version of Minecraft that players can pick.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameVersion {
    pub id: String,
    pub kind: VersionKind,
}

/// Every version of Minecraft, newest first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameVersions {
    pub latest_release: String,
    pub latest_snapshot: String,
    pub versions: Vec<GameVersion>,
}

/// What to choose from besides the releases.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct IncludedVersions {
    pub snapshots: bool,
    pub betas: bool,
    pub alphas: bool,
}

impl IncludedVersions {
    /// Whether versions of this kind are shown.
    fn has(self, kind: VersionKind) -> bool {
        match kind {
            VersionKind::Release => true,
            VersionKind::Snapshot | VersionKind::Unknown => self.snapshots,
            VersionKind::OldBeta => self.betas,
            VersionKind::OldAlpha => self.alphas,
        }
    }
}

impl GameVersions {
    /// Whether `one` came out after `other`, as far as that's known.
    pub fn is_newer(&self, one: &str, other: &str) -> bool {
        let place = |id: &str| self.versions.iter().position(|it| it.id == id);
        matches!((place(one), place(other)), (Some(one), Some(other)) if one < other)
    }

    /// The releases and what's `included`, always with `current`.
    pub fn to_choose(
        &self,
        included: IncludedVersions,
        current: Option<&str>,
    ) -> Vec<&GameVersion> {
        let shown = self
            .versions
            .iter()
            .filter(|it| included.has(it.kind) || current == Some(it.id.as_str()));
        shown.collect()
    }
}

impl Forb {
    /// Every version Mojang lists, from the cache if it's fresh or if there's no internet.
    pub async fn game_versions(&self) -> ForbResult<GameVersions> {
        let manifest = self.load_metadata(&VersionManifestItem).await?;
        let mut entries = manifest.version_entries;
        entries.sort_by_key(|entry| Reverse(entry.release_time));
        Ok(GameVersions {
            latest_release: manifest.latest.release_id,
            latest_snapshot: manifest.latest.snapshot_id,
            versions: entries
                .into_iter()
                .map(|entry| GameVersion {
                    id: entry.version_id,
                    kind: entry.kind,
                })
                .collect(),
        })
    }
}

#[cfg(test)]
mod test_versions {
    use super::{GameVersion, GameVersions, IncludedVersions, VersionKind};

    #[test]
    fn includes_only_what_was_chosen() {
        let kinds = [
            ("26w50a", VersionKind::Snapshot),
            ("26.4.1", VersionKind::Release),
            ("b1.7.3", VersionKind::OldBeta),
            ("a1.2.6", VersionKind::OldAlpha),
        ];
        let versions = GameVersions {
            latest_release: "26.4.1".into(),
            latest_snapshot: "26w50a".into(),
            versions: kinds
                .map(|(id, kind)| GameVersion {
                    id: id.into(),
                    kind,
                })
                .into(),
        };
        let shown = |included, current| {
            let shown = versions.to_choose(included, current).into_iter();
            shown.map(|it| it.id.as_str()).collect::<Vec<_>>()
        };
        let none = IncludedVersions::default();
        assert_eq!(shown(none, None), ["26.4.1"]);
        assert_eq!(shown(none, Some("a1.2.6")), ["26.4.1", "a1.2.6"]);
        let betas = IncludedVersions {
            betas: true,
            ..none
        };
        assert_eq!(shown(betas, None), ["26.4.1", "b1.7.3"]);
    }
}
