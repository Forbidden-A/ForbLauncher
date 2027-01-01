//! Modrinth and CurseForge: searching them, and installing and updating what they have.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fmt,
    path::PathBuf,
    sync::Mutex,
    time::SystemTime,
};

use serde::{Deserialize, Serialize};

mod blocked;
mod by_hand;
mod collection;
mod curseforge;
mod install;
mod modpack;
mod modrinth;
mod pack;
mod previous;
mod record;
mod replace;
mod share;
#[cfg(test)]
mod test_install;
#[cfg(test)]
mod test_update;
#[cfg(test)]
mod test_upgrade;
mod update;
mod upgrade;

pub use blocked::BlockedDownload;
pub use by_hand::{NewDownload, NewDownloads, curseforge_search, downloads_folder};
pub use collection::{Collection, collection_id};
pub(crate) use install::copy_safe;
pub use pack::PackAbout;
pub use previous::PreviousPack;
pub(crate) use previous::previous_pack;
pub(crate) use record::is_modpack;
pub use record::{AddedPack, InstalledProject};
pub(crate) use replace::{NewFiles, remember_mods};
pub use update::{FoundUpdates, Unchecked, Update};
pub(crate) use update::{KnownContent, known_content};
pub use upgrade::{Readiness, Suggested, SupportLinks};

use crate::{
    FileKind, Forb, ForbError, ForbResult, Hash, Instance, LoaderKind, http::NetworkResponse,
    lock::lock, versions::best_place,
};

/// How many projects a search returns at once.
pub(crate) const PAGE_SIZE: usize = 20;

/// A website with mods or modpacks, whose name is in files.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Platform {
    Modrinth,
    CurseForge,
}

impl Platform {
    pub const ALL: [Self; 2] = [Self::Modrinth, Self::CurseForge];
}

impl fmt::Display for Platform {
    /// Writes the platform's own name.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Modrinth => "Modrinth",
            Self::CurseForge => "CurseForge",
        })
    }
}

/// What a project is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ProjectKind {
    Mod,
    Modpack,
    ResourcePack,
    Shader,
    /// Belongs to one world.
    DataPack,
}

impl ProjectKind {
    const ALL: [Self; 5] = [
        Self::Mod,
        Self::Modpack,
        Self::ResourcePack,
        Self::Shader,
        Self::DataPack,
    ];

    /// What makes sense for `instance`, or only modpacks without one.
    pub fn all_for(instance: Option<&Instance>) -> &'static [Self] {
        match instance {
            None => &[Self::Modpack],
            Some(instance) if instance.loader.is_some() => {
                &[Self::Mod, Self::ResourcePack, Self::Shader, Self::DataPack]
            }
            // Shaders need a mod, and mods can only be there to say what they need.
            Some(_) => &[Self::ResourcePack, Self::DataPack, Self::Mod],
        }
    }

    /// Where Minecraft looks for it.
    fn folder(self) -> &'static str {
        FileKind::from(self).folder()
    }

    /// What the file at `path` in the `minecraft` folder is.
    fn of(path: &str) -> Self {
        let folder = path.split('/').next();
        Self::ALL
            .into_iter()
            .find(|it| Some(it.folder()) == folder)
            .unwrap_or(Self::Mod)
    }

    /// Where `file` belongs in the `minecraft` folder.
    fn path_of(self, file: &str) -> String {
        // Resource packs and shaders can need mods.
        let kind = if file.ends_with(".jar") {
            Self::Mod
        } else {
            self
        };
        format!("{}/{file}", kind.folder())
    }
}

/// What comes first in a search.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ProjectSort {
    /// What fits the text best, or what's popular without one.
    #[default]
    Best,
    Downloads,
    Updated,
    Newest,
}

impl ProjectSort {
    pub const ALL: [Self; 4] = [Self::Best, Self::Downloads, Self::Updated, Self::Newest];
}

/// What a platform sorts projects into, e.g., "Technology".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Category {
    pub id: String,
    pub name: String,
}

/// The text of a website.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PageText {
    Markdown(String),
    Html(String),
}

/// A picture on a project's page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    pub url: String,
    /// The same one in its full size.
    pub full_url: String,
    pub title: Option<String>,
}

/// What a project's page says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectPage {
    pub text: PageText,
    pub pictures: Vec<Picture>,
    /// Links with what they are and where they lead.
    pub links: Vec<(LinkKind, String)>,
    pub license: Option<String>,
    pub updated: Option<SystemTime>,
}

/// Where a link on a project's page leads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkKind {
    Issues,
    Source,
    Wiki,
    Discord,
    /// Where to give the makers money.
    Support,
}

/// What to look for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectSearch {
    pub platform: Platform,
    pub kind: ProjectKind,
    /// Empty shows what's popular.
    pub text: String,
    /// Only what works with this version of Minecraft.
    pub version_id: Option<String>,
    /// Only mods and modpacks for this mod loader.
    pub loader: Option<LoaderKind>,
    /// Only what's in all of these, by `Category::id`.
    pub categories: Vec<String>,
    pub sort: ProjectSort,
    /// How many projects to leave out at the start.
    pub skip: usize,
}

/// A page of a search.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundProjects {
    pub projects: Vec<Project>,
    /// The `skip` that finds more, if there's more.
    pub next: Option<usize>,
}

/// A mod, modpack and so on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Project {
    pub platform: Platform,
    pub kind: ProjectKind,
    /// Unique on its platform.
    pub id: String,
    pub name: String,
    pub summary: String,
    pub author: String,
    pub downloads: u64,
    /// The address of its picture.
    pub icon: Option<String>,
    /// The address of its page.
    pub page: String,
}

/// What a project is called where, since two platforms can use the same ID.
pub(crate) type ProjectKey = (Platform, String);

impl Project {
    /// The project without its version, for comparing it with installed ones.
    fn key(&self) -> ProjectKey {
        (self.platform, self.id.clone())
    }
}

/// One release of a project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectVersion {
    pub id: String,
    pub name: String,
    pub released: Option<SystemTime>,
    /// Neither a beta nor an alpha.
    pub stable: bool,
    pub game_versions: Vec<String>,
    /// The ones that Forb knows.
    pub loaders: Vec<LoaderKind>,
}

impl ProjectVersion {
    /// The index of the one that Forb would choose, which is the newest one that isn't a beta.
    pub fn best(versions: &[Self]) -> Option<usize> {
        best_place(versions, |it| it.stable)
    }
}

/// A file for an instance.
#[derive(Debug, Clone)]
struct ContentFile {
    /// Where it belongs in the `minecraft` folder.
    path: String,
    /// `None` if its author only allows downloads on the website.
    url: Option<String>,
    /// The address where a browser downloads it, if the platform says that.
    page: Option<String>,
    /// Where else it is.
    mirrors: Vec<String>,
    /// Its name in the store.
    sha1: String,
    /// The strongest hash that the platform knows.
    hash: Hash,
    size: u64,
    origin: Option<InstalledProject>,
    /// Whether it starts switched off.
    off: bool,
}

/// A file that a modpack can list instead of having it.
pub(crate) struct PackFile {
    pub(crate) url: String,
    pub(crate) sha1: String,
    pub(crate) sha512: String,
    pub(crate) size: u64,
}

/// One release with everything that Forb needs to install it.
#[derive(Debug, Clone)]
struct Release {
    version: ProjectVersion,
    file: ContentFile,
    /// Other projects that it doesn't work without.
    needs: Vec<Need>,
}

/// Newer releases of something that's installed.
#[derive(Debug, Clone, Default)]
struct Newer {
    /// At least as stable as the installed one.
    update: Option<Release>,
    /// Even newer than `update`, but only a beta, unlike the installed one.
    beta: Option<Release>,
}

/// A project that another one needs, and which version if that matters.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Need {
    platform: Platform,
    project: Option<String>,
    version: Option<String>,
}

/// Where Modrinth's API is.
#[derive(Debug)]
struct Api(String);

impl Default for Api {
    /// The address of the real API.
    fn default() -> Self {
        Self("https://api.modrinth.com/v2".into())
    }
}

/// Where CurseForge's API is.
#[derive(Debug)]
struct CurseForgeApi(String);

impl Default for CurseForgeApi {
    /// The address of the real API.
    fn default() -> Self {
        Self("https://api.curseforge.com/v1".into())
    }
}

/// What Forb knows about the platforms while it's running.
#[derive(Debug, Default)]
pub(crate) struct Platforms {
    api: Api,
    curseforge: CurseForgeApi,
    blocked: blocked::BlockedDownloads,
    /// Mods that no platform knows, and when they changed.
    unknown_mods: Mutex<HashMap<PathBuf, SystemTime>>,
    /// Releases whose files aren't on the other platform.
    without_twin: Mutex<HashSet<InstalledProject>>,
}

/// How the paths of projects on Modrinth start, unlike the ones of users.
const PROJECT_LINKS: [&str; 7] = [
    "mod",
    "modpack",
    "plugin",
    "datapack",
    "shader",
    "resourcepack",
    "project",
];

impl Platforms {
    /// Asks again about mods that no platform knew, since there's another key.
    pub(crate) fn forget_unknown_mods(&self) {
        lock(&self.unknown_mods).clear();
        lock(&self.without_twin).clear();
    }
}

impl Forb {
    /// Searches a platform for projects.
    pub async fn search_projects(&self, search: &ProjectSearch) -> ForbResult<FoundProjects> {
        match search.platform {
            Platform::Modrinth => self.search_modrinth(search).await,
            Platform::CurseForge => self.search_curseforge(search).await,
        }
    }

    /// What a platform sorts projects of `kind` into.
    pub async fn categories(
        &self,
        platform: Platform,
        kind: ProjectKind,
    ) -> ForbResult<Vec<Category>> {
        match platform {
            Platform::Modrinth => self.modrinth_categories(kind).await,
            Platform::CurseForge => self.curseforge_categories(kind).await,
        }
    }

    /// What the project's page says.
    pub async fn project_page(&self, project: &Project) -> ForbResult<ProjectPage> {
        match project.platform {
            Platform::Modrinth => self.modrinth_page(&project.id).await,
            Platform::CurseForge => self.curseforge_page(&project.id).await,
        }
    }

    /// What's new in a version.
    pub async fn changelog(&self, version: &InstalledProject) -> ForbResult<PageText> {
        match version.platform {
            Platform::Modrinth => self.modrinth_changelog(&version.version).await,
            Platform::CurseForge => {
                self.curseforge_changelog(&version.project, &version.version)
                    .await
            }
        }
    }

    /// The projects with these IDs, in any order.
    pub async fn projects(&self, platform: Platform, ids: &[String]) -> ForbResult<Vec<Project>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        match platform {
            Platform::Modrinth => self.modrinth_projects(ids).await,
            Platform::CurseForge => self.curseforge_projects(ids).await,
        }
    }

    /// The projects with these IDs on their platforms, in any order.
    pub(crate) async fn projects_of(
        &self,
        keys: impl IntoIterator<Item = ProjectKey>,
    ) -> ForbResult<Vec<Project>> {
        let mut ids: BTreeMap<Platform, Vec<String>> = BTreeMap::new();
        for (platform, id) in keys {
            ids.entry(platform).or_default().push(id);
        }
        let mut found = Vec::new();
        for (platform, ids) in ids {
            found.extend(self.projects(platform, &ids).await?);
        }
        Ok(found)
    }

    /// The releases of a project, newest first.
    async fn releases(
        &self,
        platform: Platform,
        project: &str,
        kind: ProjectKind,
        version_id: Option<&str>,
        loader: Option<LoaderKind>,
    ) -> ForbResult<Vec<Release>> {
        match platform {
            Platform::Modrinth => {
                self.modrinth_releases(project, kind, version_id, loader)
                    .await
            }
            Platform::CurseForge => {
                self.curseforge_releases(project, kind, version_id, loader)
                    .await
            }
        }
    }

    /// One version of a project, or `None` if it has no file.
    async fn release(
        &self,
        platform: Platform,
        version: &str,
        kind: ProjectKind,
    ) -> ForbResult<Option<Release>> {
        match platform {
            Platform::Modrinth => self.modrinth_release(version, kind).await,
            Platform::CurseForge => self.curseforge_release(version).await,
        }
    }

    /// The project that a link leads to, and the version if the link names one.
    pub async fn project_from_link(&self, link: &str) -> ForbResult<(Project, Option<String>)> {
        let link = link.trim();
        let not_one = || ForbError::NotAProject(link.into());
        let path = link
            .split(['?', '#'])
            .next()
            .unwrap_or(link)
            .trim_start_matches("https://")
            .trim_start_matches("http://");
        let mut parts = path.trim_end_matches('/').split('/');
        let host = parts.next().unwrap_or_default().trim_start_matches("www.");
        let parts: Vec<_> = parts.collect();
        let found = match (host, parts.as_slice()) {
            ("modrinth.com", [kind, slug, rest @ ..]) if PROJECT_LINKS.contains(kind) => {
                self.modrinth_link(slug, rest).await?
            }
            ("curseforge.com", ["minecraft", class, slug, rest @ ..]) => {
                self.curseforge_link(class, slug, rest).await?
            }
            _ => None,
        };
        found.ok_or_else(not_one)
    }

    /// The project on Modrinth that a link calls `slug`, and the version in the `rest` of it.
    async fn modrinth_link(
        &self,
        slug: &str,
        rest: &[&str],
    ) -> ForbResult<Option<(Project, Option<String>)>> {
        let found = self.modrinth_projects(&[slug.to_owned()]).await?;
        let Some(project) = found.into_iter().next() else {
            return Ok(None);
        };
        let version = match rest {
            ["version", version, ..] => {
                let versions = self.project_versions(&project, None, None).await?;
                let found = versions
                    .into_iter()
                    .find(|it| it.id == *version || it.name == *version);
                found.map(|it| it.id)
            }
            _ => None,
        };
        Ok(Some((project, version)))
    }

    /// The project on CurseForge that a link calls `slug`, and the file in the `rest` of it.
    async fn curseforge_link(
        &self,
        class: &str,
        slug: &str,
        rest: &[&str],
    ) -> ForbResult<Option<(Project, Option<String>)>> {
        let Some(kind) = curseforge::kind_in_link(class) else {
            return Ok(None);
        };
        let found = self.curseforge_by_slug(kind, slug).await?;
        let version = match rest {
            ["files" | "download" | "install", file, ..] => file.parse::<u64>().ok(),
            _ => None,
        };
        Ok(found.map(|project| (project, version.map(|it| it.to_string()))))
    }

    /// The versions of `project` that work with an instance, newest first, where `None`
    /// means any version of Minecraft, or any mod loader that Forb knows.
    pub async fn project_versions(
        &self,
        project: &Project,
        version_id: Option<&str>,
        loader: Option<LoaderKind>,
    ) -> ForbResult<Vec<ProjectVersion>> {
        // Only mods and modpacks depend on a mod loader.
        let loader = loader.filter(|_| project.kind == ProjectKind::Mod);
        let releases = self
            .releases(
                project.platform,
                &project.id,
                project.kind,
                version_id,
                loader,
            )
            .await?;
        let versions = releases.into_iter().map(|it| it.version);
        // On CurseForge, not every author says which mod loader a modpack has.
        let has_loader =
            project.platform == Platform::Modrinth && project.kind == ProjectKind::Modpack;
        let playable = |version: &ProjectVersion| !has_loader || !version.loaders.is_empty();
        Ok(versions.filter(playable).collect())
    }

    /// The bytes of a picture on a website.
    pub async fn fetch_picture(&self, origin: &str) -> ForbResult<Vec<u8>> {
        /// A bigger one is a mistake.
        const MAX_SIZE: usize = 16 * 1024 * 1024;

        let response = self.inner.network.get(origin.to_owned(), None).await?;
        let mut bytes = Vec::new();
        if let NetworkResponse::Body(mut body) = response {
            while let Some(chunk) = body.next_chunk().await? {
                bytes.extend(chunk);
                if bytes.len() > MAX_SIZE {
                    return Err(ForbError::InvalidContent {
                        origin: origin.into(),
                        path: origin.into(),
                    });
                }
            }
        }
        Ok(bytes)
    }
}

/// Makes `text` safe for the part of an address after the "?".
fn encoded(text: &str) -> String {
    let mut encoded = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            encoded.push(byte.into());
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}

#[cfg(test)]
mod test_platform {
    use super::encoded;

    #[test]
    fn encodes_everything_special() {
        assert_eq!(encoded("a-b_c.1"), "a-b_c.1");
        assert_eq!(encoded("a b&c=ü\""), "a%20b%26c%3D%C3%BC%22");
    }
}
