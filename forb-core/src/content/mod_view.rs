//! Which mods a list shows, and in what order.

use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet, HashSet},
};

use super::{InstanceContent, Mod};

/// How mods are sorted.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ModSort {
    /// The ones with updates come first.
    #[default]
    Updates,
    Name,
    /// The one that changed last comes first.
    Changed,
    /// The biggest one comes first.
    Size,
    /// The ones with problems come first.
    Problems,
}

impl ModSort {
    pub const ALL: [Self; 5] = [
        Self::Updates,
        Self::Name,
        Self::Changed,
        Self::Size,
        Self::Problems,
    ];
}

/// Whose mods a list shows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ShownMods {
    #[default]
    All,
    /// The ones that the player added.
    Own,
    /// The ones that came with a modpack.
    Packs,
}

impl ShownMods {
    pub const ALL: [Self; 3] = [Self::All, Self::Own, Self::Packs];

    /// Whether the list shows `one`.
    fn has(self, one: &Mod) -> bool {
        let is_from_pack = one.is_from_modpack || one.pack.is_some();
        match self {
            Self::All => true,
            Self::Own => !is_from_pack,
            Self::Packs => is_from_pack,
        }
    }
}

/// What the player wants to see of an instance's mods.
#[derive(Debug, Clone, Default)]
pub struct ModView {
    pub shown: ShownMods,
    pub sort: ModSort,
    /// Only shows mods with this in their name or ID.
    pub text: String,
    /// The groups that don't show their mods, where `None` is for the mods without one.
    pub closed: HashSet<Option<String>>,
}

/// A line in a list of mods.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModLine {
    /// The name of a group, or `None` for the mods without one, and how many it has.
    Group(Option<String>, usize),
    /// The place of a mod in `InstanceContent::mods`.
    Mod(usize),
}

impl InstanceContent {
    /// The lines of a list with these mods, where `updates` has the paths of the ones with
    /// a newer version.
    pub fn mod_lines(&self, view: &ModView, updates: &HashSet<String>) -> Vec<ModLine> {
        let text = view.text.to_lowercase();
        let is_shown = |index: &usize| {
            let one = &self.mods[*index];
            let id = one.id.as_deref().unwrap_or_default();
            view.shown.has(one) && (one.name.to_lowercase().contains(&text) || id.contains(&text))
        };
        let mut order: Vec<_> = (0..self.mods.len()).filter(is_shown).collect();

        // The mods are sorted by name already, which stays so among equals.
        match view.sort {
            ModSort::Name => {}
            ModSort::Updates => {
                order.sort_by_cached_key(|it| !updates.contains(&self.mods[*it].path()));
            }
            ModSort::Changed => order.sort_by_key(|it| Reverse(self.mods[*it].changed_at)),
            ModSort::Size => order.sort_by_key(|it| Reverse(self.mods[*it].size)),
            ModSort::Problems => order.sort_by_key(|it| self.mods[*it].problems.is_empty()),
        }

        // A search looks into closed groups too.
        let closed = if text.is_empty() {
            &view.closed
        } else {
            &HashSet::new()
        };
        lines(&self.mods, &order, closed)
    }

    /// The names of the groups that the mods are in.
    pub fn mod_groups(&self) -> BTreeSet<String> {
        let groups = self.mods.iter().filter_map(|it| it.group.clone());
        groups.collect()
    }
}

/// The lines for the mods in `order`, sorted into groups if there are any, without the mods in
/// the groups of `closed`.
fn lines(mods: &[Mod], order: &[usize], closed: &HashSet<Option<String>>) -> Vec<ModLine> {
    let mut groups: BTreeMap<(bool, String), Vec<usize>> = BTreeMap::new();
    for index in order {
        // The ones without a group come last.
        let group = mods[*index].group.clone();
        let key = (group.is_none(), group.unwrap_or_default());
        groups.entry(key).or_default().push(*index);
    }
    if groups.keys().all(|(has_none, _)| *has_none) {
        return order.iter().copied().map(ModLine::Mod).collect();
    }

    let mut lines = Vec::new();
    for ((has_none, name), places) in groups {
        let name = (!has_none).then_some(name);
        lines.push(ModLine::Group(name.clone(), places.len()));
        if !closed.contains(&name) {
            lines.extend(places.into_iter().map(ModLine::Mod));
        }
    }
    lines
}

#[cfg(test)]
mod test_mod_view {
    use std::{
        collections::HashSet,
        time::{Duration, SystemTime},
    };

    use super::{InstanceContent, Mod, ModLine, ModSort, ModView, ShownMods, lines};
    use crate::ModProblem;

    fn found(name: &str, group: Option<&str>) -> Mod {
        Mod {
            file: format!("{name}.jar"),
            name: name.into(),
            version: None,
            on: true,
            id: None,
            description: None,
            origin: None,
            locked: false,
            pack: None,
            is_from_modpack: false,
            group: group.map(Into::into),
            problems: Vec::new(),
            needs: Vec::new(),
            needed_by: Vec::new(),
            changed_at: SystemTime::now(),
            size: 0,
        }
    }

    #[test]
    fn sorts_mods_into_groups() {
        let mods = [
            found("a", None),
            found("b", Some("Z")),
            found("c", Some("A")),
            found("d", None),
        ];
        let group = |name: Option<&str>, count| ModLine::Group(name.map(Into::into), count);
        let mut closed = HashSet::new();
        assert_eq!(
            lines(&mods, &[3, 2, 1, 0], &closed),
            [
                group(Some("A"), 1),
                ModLine::Mod(2),
                group(Some("Z"), 1),
                ModLine::Mod(1),
                group(None, 2),
                ModLine::Mod(3),
                ModLine::Mod(0),
            ]
        );
        closed.insert(None);
        assert_eq!(lines(&mods, &[0, 1], &closed).len(), 3);
        // Without any group, there are no headers.
        assert_eq!(
            lines(&mods, &[3, 0], &closed),
            [ModLine::Mod(3), ModLine::Mod(0)]
        );
    }

    #[test]
    fn knows_what_the_player_added() {
        let own = found("a", None);
        let base = Mod {
            is_from_modpack: true,
            ..own.clone()
        };
        let added = Mod {
            pack: Some("P".into()),
            ..own.clone()
        };
        let has = |shown: ShownMods| [&own, &base, &added].map(|it| shown.has(it));
        assert_eq!(has(ShownMods::Own), [true, false, false]);
        assert_eq!(has(ShownMods::Packs), [false, true, true]);
        assert_eq!(has(ShownMods::All), [true; 3]);
    }

    #[test]
    fn sorts_and_filters() {
        let day = |count: u64| SystemTime::UNIX_EPOCH + Duration::from_secs(count * 24 * 60 * 60);
        let content = InstanceContent {
            mods: vec![
                Mod {
                    size: 5,
                    changed_at: day(1),
                    ..found("Alpha", None)
                },
                Mod {
                    size: 9,
                    changed_at: day(2),
                    problems: vec![ModProblem::Twice],
                    ..found("Beta", None)
                },
                Mod {
                    id: Some("gamma-lib".into()),
                    changed_at: day(3),
                    ..found("Gamma", Some("Libraries"))
                },
            ],
            ..InstanceContent::default()
        };
        let shown = |view: &ModView| -> Vec<usize> {
            let lines = content.mod_lines(view, &HashSet::from(["mods/Gamma.jar".into()]));
            let places = lines.into_iter().filter_map(|it| match it {
                ModLine::Mod(index) => Some(index),
                ModLine::Group(..) => None,
            });
            places.collect()
        };
        // The group with a name always comes first.
        for (sort, expected) in [
            (ModSort::Name, [2, 0, 1]),
            (ModSort::Size, [2, 1, 0]),
            (ModSort::Changed, [2, 1, 0]),
            (ModSort::Problems, [2, 1, 0]),
            (ModSort::Updates, [2, 0, 1]),
        ] {
            let view = ModView {
                sort,
                ..ModView::default()
            };
            assert_eq!(shown(&view), expected, "{sort:?}");
        }

        let mut view = ModView {
            closed: HashSet::from([Some("Libraries".into())]),
            ..ModView::default()
        };
        assert_eq!(shown(&view), [0, 1]);
        for (text, expected) in [("BETA", &[1][..]), ("lib", &[2]), ("zzz", &[])] {
            view.text = text.into();
            assert_eq!(shown(&view), expected, "{text}");
        }
        assert_eq!(content.mod_groups(), ["Libraries".to_owned()].into());
    }
}
