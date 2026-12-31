//! Which mods a search tries next, and what its answers mean.

use std::{collections::HashSet, mem};

use serde::{Deserialize, Serialize};

use super::{
    super::{Jar, ModInfo, NamedMod, problems::needs_of, shown_name},
    BadMod, ProblemSearch,
};

/// The version of `search.json` that this Forb writes.
pub(super) const SEARCH_VERSION: u32 = 1;

/// How often `count` can be halved until one is left.
pub(super) fn halves(count: usize) -> usize {
    count.next_power_of_two().trailing_zeros() as usize
}

/// `search.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Search {
    pub(super) version: u32,
    /// Everything that was switched on, where what a mod needs comes before it.
    pub(super) mods: Vec<SearchedMod>,
    /// Mods that the problem doesn't happen without, by their place in `mods`.
    pub(super) bad: Vec<usize>,
    /// The problem is gone with the bad ones and this many of the first mods.
    pub(super) gone_with: Option<usize>,
    /// The problem is there with the bad ones and this many of the first mods.
    pub(super) there_with: usize,
    /// Whether the game was started with the mods that are on now.
    #[serde(default)]
    pub(super) started: bool,
    /// Whether every bad mod is known.
    pub(super) done: bool,
}

/// A mod that a search switches on and off.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct SearchedMod {
    #[serde(flatten)]
    pub(super) known_as: NamedMod,
    /// The places of the mods that it doesn't work without.
    pub(super) needs: Vec<usize>,
}

impl Search {
    /// A search that still suspects every one of `mods`.
    pub(super) fn new(mods: Vec<SearchedMod>) -> Self {
        Self {
            version: SEARCH_VERSION,
            there_with: mods.len(),
            mods,
            bad: Vec::new(),
            gone_with: None,
            started: false,
            done: false,
        }
    }

    /// How many of the first mods to try next, together with the bad ones.
    fn next_count(&self) -> usize {
        match self.gone_with {
            Some(gone) => gone + (self.there_with - gone) / 2,
            // Most of the time, one mod is enough.
            None if !self.bad.is_empty() => 0,
            None => self.there_with / 2,
        }
    }

    /// The places of `wanted`, and of everything that those need.
    fn with_needs(&self, wanted: impl IntoIterator<Item = usize>) -> HashSet<usize> {
        let mut places = HashSet::new();
        let mut unchecked: Vec<_> = wanted.into_iter().collect();
        while let Some(place) = unchecked.pop() {
            if places.insert(place) {
                unchecked.extend(&self.mods[place].needs);
            }
        }
        places
    }

    /// The places of the mods to switch on for the next start.
    pub(super) fn on(&self) -> HashSet<usize> {
        self.with_needs((0..self.next_count()).chain(self.bad.iter().copied()))
    }

    /// Notes whether the problem was there with the mods that are on.
    pub(super) fn answer(&mut self, still_there: bool) {
        if self.done {
            return;
        }
        let tried = self.next_count();
        self.started = false;
        if still_there {
            self.there_with = tried;
        } else {
            self.gone_with = Some(tried);
        }

        let is_found = match self.gone_with {
            Some(gone) => self.there_with == gone + 1,
            None => false,
        };
        if self.there_with == 0 {
            self.done = true;
        } else if is_found {
            // The last one makes the difference, maybe together with others.
            self.there_with -= 1;
            self.bad.push(self.there_with);
            self.gone_with = None;
            self.done = self.there_with == 0;
        }
    }

    /// The places of the mods that don't work without the one at `place`, also through others.
    pub(super) fn needing(&self, place: usize) -> Vec<usize> {
        let others = (0..self.mods.len()).filter(|it| *it != place);
        others
            .filter(|it| self.with_needs([*it]).contains(&place))
            .collect()
    }

    /// What the player sees of the search.
    pub(super) fn state(&self) -> ProblemSearch {
        if self.done && self.bad.is_empty() {
            return ProblemSearch::NoMod;
        }
        if self.done {
            let bad = self.bad.iter().map(|place| {
                let needing = self.needing(*place).into_iter();
                BadMod {
                    known_as: self.mods[*place].known_as.clone(),
                    needed_by: needing
                        .map(|it| self.mods[it].known_as.name.clone())
                        .collect(),
                }
            });
            return ProblemSearch::Found(bad.collect());
        }

        // Each start halves what's possible.
        let possible = self.there_with - self.gone_with.map_or(0, |it| it + 1) + 1;
        // Without a bad one, the last start makes sure.
        let last_start = usize::from(self.bad.is_empty());
        ProblemSearch::Try {
            started: self.started,
            on: self.on().len(),
            of: self.mods.len(),
            starts_left: match self.gone_with {
                None if !self.bad.is_empty() => 1,
                _ => halves(possible) + last_start,
            },
        }
    }
}

/// The mods that are switched on, where what a mod needs comes before it if they don't need each
/// other.
pub(super) fn sorted(mods: &[(Jar, ModInfo)]) -> Vec<SearchedMod> {
    /// Adds `place` after everything it needs.
    fn visit(place: usize, needs: &[Vec<usize>], seen: &mut [bool], order: &mut Vec<usize>) {
        if mem::replace(&mut seen[place], true) {
            return;
        }
        for needed in &needs[place] {
            visit(*needed, needs, seen, order);
        }
        order.push(place);
    }

    let needs = needs_of(mods);
    let mut order = Vec::new();
    let mut seen = vec![false; mods.len()];
    for (place, (jar, _)) in mods.iter().enumerate() {
        if jar.on {
            visit(place, &needs, &mut seen, &mut order);
        }
    }

    let mut places = vec![0; mods.len()];
    for (new, old) in order.iter().enumerate() {
        places[*old] = new;
    }
    let sorted = order.into_iter().map(|old| {
        let (jar, info) = &mods[old];
        SearchedMod {
            known_as: NamedMod {
                file: jar.file.clone(),
                name: shown_name(jar, info),
            },
            needs: needs[old].iter().map(|it| places[*it]).collect(),
        }
    });
    sorted.collect()
}
