//! Why a mod may not work in its instance.

use std::collections::{BTreeSet, HashMap, HashSet};

use super::{
    Jar, ModInfo,
    mod_info::{Range, any_has},
    shown_name,
};
use crate::{Loader, LoaderKind};

/// What's wrong with a mod.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModProblem {
    /// Its file can't be opened, e.g., as it's broken or no mod.
    Unreadable,
    /// The instance has no mod loader.
    NoLoader,
    /// It's for these mod loaders.
    WrongLoader(Vec<LoaderKind>),
    /// It's for other versions of Minecraft.
    WrongMinecraft,
    /// It needs a mod with this ID, which isn't there.
    Missing(String),
    /// It needs this mod, which is switched off.
    Off {
        name: String,
        /// Its path in the `minecraft` folder while it's switched on.
        path: String,
    },
    /// It needs another version of the mod with this name.
    OtherVersion(String),
    /// Its makers say that it doesn't work with the mod with this name.
    Breaks(String),
    /// Another file has the same mod.
    Twice,
}

/// The IDs that count as there, as the game, Java or a mod loader has them.
const ALWAYS_THERE: [&str; 9] = [
    "minecraft",
    "java",
    "fabricloader",
    "fabric-loader",
    "quilt_loader",
    "quilt_base",
    "forge",
    "neoforge",
    "mixinextras",
];
/// The ID of the mod that lets Forge and NeoForge run mods for Fabric.
const CONNECTOR: &str = "connector";

/// The places of the mods that each one needs, counting only mods that are switched on.
pub(super) fn needs_of(mods: &[(Jar, ModInfo)]) -> Vec<Vec<usize>> {
    let on = || mods.iter().enumerate().filter(|(_, (jar, _))| jar.on);
    let mut by_id: HashMap<&str, usize> = HashMap::new();
    for (index, (_, info)) in on() {
        by_id.extend(info.provides.iter().map(|id| (id.as_str(), index)));
    }
    // A mod itself counts more than a copy of it inside of another one.
    for (index, (_, info)) in on() {
        by_id.extend(info.id.iter().map(|id| (id.as_str(), index)));
    }

    let mut all = vec![Vec::new(); mods.len()];
    for (index, (_, info)) in on() {
        let needs: BTreeSet<_> = info
            .needs
            .iter()
            .filter(|it| !ALWAYS_THERE.contains(&it.as_str()))
            .filter(|it| !info.provides.contains(it))
            .filter_map(|it| by_id.get(it.as_str()))
            .collect();
        all[index] = needs
            .into_iter()
            .copied()
            .filter(|it| *it != index)
            .collect();
    }
    all
}

/// How a mod is connected to the others, by their names.
#[derive(Debug, Clone, Default)]
pub(super) struct ModLinks {
    pub(super) needs: Vec<String>,
    pub(super) needed_by: Vec<String>,
}

/// The links of each mod, counting only mods that are switched on.
pub(super) fn links(mods: &[(Jar, ModInfo)]) -> Vec<ModLinks> {
    let name = |index: usize| shown_name(&mods[index].0, &mods[index].1);
    let mut links = vec![ModLinks::default(); mods.len()];
    for (index, needs) in needs_of(mods).into_iter().enumerate() {
        for needed in needs {
            links[index].needs.push(name(needed));
            links[needed].needed_by.push(name(index));
        }
    }
    for ModLinks { needs, needed_by } in &mut links {
        needs.sort_by_key(|it| it.to_lowercase());
        needed_by.sort_by_key(|it| it.to_lowercase());
    }
    links
}

/// Whether the version of a mod is in one of `ranges`, or `None` if Forb can't tell, e.g., for a
/// beta.
fn fits(info: &ModInfo, ranges: &[Range]) -> Option<bool> {
    // A beta comes before its version, which the ranges don't know.
    let version = info.version.as_deref().filter(|it| !it.contains('-'))?;
    any_has(ranges, version)
}

/// The problems of every mod in `mods` that's switched on, by its place.
pub(super) fn find(
    mods: &[(Jar, ModInfo)],
    version_id: &str,
    loader: Option<&Loader>,
) -> Vec<Vec<ModProblem>> {
    let setup = Setup::new(mods, version_id, loader);
    let problems = mods.iter().map(|(jar, info)| {
        if jar.on {
            setup.problems_of(info)
        } else {
            Vec::new()
        }
    });
    problems.collect()
}

/// What a mod has to work with: the version of Minecraft, the mod loader and the other mods.
struct Setup<'a> {
    version_id: &'a str,
    loader: Option<LoaderKind>,
    /// The IDs of everything that's switched on or always there.
    ids: HashSet<&'a str>,
    /// How many files that are switched on have the mod with an ID.
    counts: HashMap<&'a str, usize>,
    /// The mods that are switched on.
    on_by_id: HashMap<&'a str, &'a (Jar, ModInfo)>,
    /// The mods that are switched off.
    off_by_id: HashMap<&'a str, &'a (Jar, ModInfo)>,
    /// The IDs of mods inside of other mods, whose version isn't known: the mod loader takes the
    /// newest copy.
    ids_inside: HashSet<&'a str>,
    /// Whether Connector is there, which runs mods for Fabric on NeoForge and Forge.
    has_connector: bool,
}

impl<'a> Setup<'a> {
    /// Sorts the mods of an instance for the checks.
    fn new(mods: &'a [(Jar, ModInfo)], version_id: &'a str, loader: Option<&Loader>) -> Self {
        let mut ids = HashSet::from(ALWAYS_THERE);
        let mut counts: HashMap<&str, usize> = HashMap::new();
        let mut ids_inside = HashSet::new();
        for (_, info) in mods.iter().filter(|(jar, _)| jar.on) {
            ids.extend(info.id.iter().chain(&info.provides).map(String::as_str));
            ids_inside.extend(info.provides.iter().map(String::as_str));
            if let Some(id) = &info.id {
                *counts.entry(id).or_default() += 1;
            }
        }
        let by_id = |on: bool| {
            let switched = mods.iter().filter(move |(jar, _)| jar.on == on);
            switched
                .filter_map(|found| Some((found.1.id.as_deref()?, found)))
                .collect::<HashMap<_, _>>()
        };
        Self {
            version_id,
            loader: loader.map(|it| it.kind),
            has_connector: ids.contains(CONNECTOR),
            ids,
            counts,
            on_by_id: by_id(true),
            off_by_id: by_id(false),
            ids_inside,
        }
    }

    /// Everything that's wrong with a mod, or only the first thing if it can't work at all.
    fn problems_of(&self, info: &ModInfo) -> Vec<ModProblem> {
        if info.loaders.is_empty() {
            return if info.is_library {
                Vec::new()
            } else {
                vec![ModProblem::Unreadable]
            };
        }
        let Some(loader) = self.loader else {
            return vec![ModProblem::NoLoader];
        };
        if !info.loaders.iter().any(|it| self.runs(loader, *it)) {
            return vec![ModProblem::WrongLoader(info.loaders.clone())];
        }

        let mut problems = Vec::new();
        if info.fits_minecraft(self.version_id) == Some(false) {
            problems.push(ModProblem::WrongMinecraft);
        }
        let is_twice = |id: &String| self.counts.get(id.as_str()).is_some_and(|it| *it > 1);
        if info.id.as_ref().is_some_and(is_twice) {
            problems.push(ModProblem::Twice);
        }
        // Connector gives mods for Fabric what they need in its own way.
        if !self.has_connector {
            problems.extend(self.missing(info));
        }
        problems.extend(self.wrong_versions(info));
        problems
    }

    /// Whether `loader` runs mods for `kind`.
    fn runs(&self, loader: LoaderKind, kind: LoaderKind) -> bool {
        match loader {
            LoaderKind::Quilt => matches!(kind, LoaderKind::Quilt | LoaderKind::Fabric),
            // The first versions of NeoForge still ran mods for Forge.
            LoaderKind::NeoForge if self.version_id == "1.20.1" => {
                matches!(kind, LoaderKind::NeoForge | LoaderKind::Forge)
            }
            LoaderKind::NeoForge | LoaderKind::Forge if self.has_connector => {
                kind == loader || kind == LoaderKind::Fabric
            }
            loader => kind == loader,
        }
    }

    /// The mods that a mod needs and that are missing or switched off.
    fn missing(&self, info: &ModInfo) -> impl Iterator<Item = ModProblem> {
        let missing = info
            .needs
            .iter()
            .filter(|id| !self.ids.contains(id.as_str()));
        missing.map(|id| match self.off_by_id.get(id.as_str()) {
            Some((jar, off)) => ModProblem::Off {
                name: shown_name(jar, off),
                path: jar.key(),
            },
            None => ModProblem::Missing(id.clone()),
        })
    }

    /// The other mods whose version a mod doesn't work with.
    fn wrong_versions(&self, info: &ModInfo) -> Vec<ModProblem> {
        let with_known_version = |id: &str| {
            let found = self.on_by_id.get(id);
            found.filter(|_| !self.ids_inside.contains(id))
        };
        let mut problems = Vec::new();
        for (id, ranges) in &info.wants {
            if let Some((jar, other)) = with_known_version(id)
                && fits(other, ranges) == Some(false)
            {
                problems.push(ModProblem::OtherVersion(shown_name(jar, other)));
            }
        }
        for (id, ranges) in &info.breaks {
            if let Some((jar, other)) = with_known_version(id)
                && fits(other, ranges) == Some(true)
            {
                problems.push(ModProblem::Breaks(shown_name(jar, other)));
            }
        }
        problems
    }
}

#[cfg(test)]
mod test_problems {
    use std::path::PathBuf;

    use super::{ModProblem, find, links};
    use crate::{
        Loader, LoaderKind,
        content::{Jar, ModInfo},
    };

    fn found(id: &str, on: bool, needs: &[&str], provides: &[&str]) -> (Jar, ModInfo) {
        let owned = |it: &[&str]| it.iter().map(|it| (*it).to_owned()).collect();
        let jar = Jar {
            path: PathBuf::new(),
            file: format!("{id}.jar"),
            on,
        };
        let info = ModInfo {
            id: Some(id.into()),
            name: Some(id.to_uppercase()),
            needs: owned(needs),
            provides: owned(provides),
            ..ModInfo::default()
        };
        (jar, info)
    }

    #[test]
    fn looks_at_the_versions_of_other_mods() {
        let with = |id: &str, on: bool, version: &str, wants: &str, breaks: &str| {
            let (jar, _) = found(id, on, &[], &[]);
            let text = format!(
                r#"{{"id":"{id}","version":"{version}","depends":{{{wants}}},"breaks":{{{breaks}}}}}"#
            );
            let mut info = ModInfo::from_fabric(&text);
            info.loaders.push(LoaderKind::Fabric);
            (jar, info)
        };
        let loader = Loader {
            kind: LoaderKind::Fabric,
            version: "0.18.0".into(),
        };
        let problems = |wants: &str, breaks: &str, version: &str| {
            let mods = [
                with("extra", true, "1", wants, breaks),
                with("sodium", true, version, "", ""),
                with("api", false, "1", "", ""),
            ];
            find(&mods, "1.21.1", Some(&loader)).swap_remove(0)
        };
        let old = r#""sodium":["<0.6.0","0.7.x"]"#;
        assert_eq!(
            problems(old, "", "0.8.15+mc1.21"),
            [ModProblem::OtherVersion("sodium".into())]
        );
        assert_eq!(problems(old, "", "0.7.2"), []);
        // Nobody can tell what this one is.
        assert_eq!(problems(old, "", "mc1.21-0.8.15"), []);
        assert_eq!(
            problems("", old, "0.5.0"),
            [ModProblem::Breaks("sodium".into())]
        );
        assert_eq!(problems("", old, "0.8.15"), []);
        let off = ModProblem::Off {
            name: "api".into(),
            path: "/api.jar".into(),
        };
        assert_eq!(
            problems(r#""api":"*","gone":"*""#, "", "1"),
            [off, ModProblem::Missing("gone".into())]
        );

        let mods = [with("extra", true, "1", "", "")];
        assert_eq!(find(&mods, "1.21.1", None), [[ModProblem::NoLoader]]);
    }

    #[test]
    fn knows_who_needs_whom() {
        let mods = [
            // Has its own copy of the library too.
            found("zoom", true, &["api", "minecraft", "lib"], &["lib"]),
            found("api", true, &[], &["api-base"]),
            found("fast", true, &["api-base", "lib", "gone"], &[]),
            found("lib", true, &[], &[]),
            found("off", false, &["api"], &[]),
        ];
        let links: Vec<_> = links(&mods)
            .iter()
            .map(|it| (it.needs.join(" "), it.needed_by.join(" ")))
            .collect();
        let link = |needs: &str, by: &str| (needs.to_owned(), by.to_owned());
        let expected = [
            link("API", ""),
            link("", "FAST ZOOM"),
            link("API LIB", ""),
            link("", "FAST"),
            link("", ""),
        ];
        assert_eq!(links, expected);
    }
}
