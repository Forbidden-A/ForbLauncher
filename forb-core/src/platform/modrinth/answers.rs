//! What Modrinth answers, and what that is for Forb.

use chrono::{DateTime, Utc};
use serde::Deserialize;

use super::super::{
    ContentFile, InstalledProject, LinkKind, Need, PageText, Picture, Platform, Project,
    ProjectKind, ProjectPage, ProjectVersion, Release,
};
use crate::{Hash, LoaderKind};

#[derive(Debug, Deserialize)]
pub(super) struct SearchAnswer {
    pub(super) hits: Vec<Hit>,
    pub(super) total_hits: usize,
}

#[derive(Debug, Deserialize)]
pub(super) struct Hit {
    project_id: String,
    slug: Option<String>,
    title: String,
    description: String,
    author: String,
    /// The team that owns it, which says more than one of its members.
    organization: Option<String>,
    downloads: u64,
    icon_url: Option<String>,
}

#[derive(Debug, Deserialize)]
pub(super) struct Version {
    pub(super) id: String,
    pub(super) project_id: String,
    version_number: String,
    version_type: String,
    pub(super) date_published: DateTime<Utc>,
    #[serde(default)]
    game_versions: Vec<String>,
    #[serde(default)]
    loaders: Vec<String>,
    #[serde(default)]
    pub(super) dependencies: Vec<Dependency>,
    pub(super) files: Vec<File>,
}

#[derive(Debug, Deserialize)]
pub(super) struct Dependency {
    pub(super) project_id: Option<String>,
    version_id: Option<String>,
    pub(super) dependency_type: String,
}

#[derive(Debug, Deserialize)]
pub(super) struct File {
    pub(super) hashes: Hashes,
    pub(super) url: String,
    filename: String,
    primary: bool,
    pub(super) size: u64,
}

#[derive(Debug, Deserialize)]
pub(super) struct CategoryTag {
    pub(super) name: String,
    pub(super) project_type: String,
}

/// A project's page.
#[derive(Debug, Deserialize)]
pub(super) struct FullProject {
    id: String,
    slug: Option<String>,
    project_type: String,
    #[serde(default)]
    pub(super) loaders: Vec<String>,
    title: String,
    description: String,
    #[serde(default)]
    body: String,
    downloads: u64,
    icon_url: Option<String>,
    updated: DateTime<Utc>,
    license: Option<License>,
    #[serde(default)]
    gallery: Vec<GalleryPicture>,
    issues_url: Option<String>,
    source_url: Option<String>,
    wiki_url: Option<String>,
    discord_url: Option<String>,
    #[serde(default)]
    pub(super) donation_urls: Vec<Donation>,
    #[serde(default)]
    pub(super) game_versions: Vec<String>,
}

/// Where to give a project's makers money.
#[derive(Debug, Deserialize)]
pub(super) struct Donation {
    pub(super) url: String,
}

#[derive(Debug, Deserialize)]
struct License {
    id: String,
    name: String,
}

#[derive(Debug, Deserialize)]
struct GalleryPicture {
    url: String,
    /// The one in full size.
    raw_url: Option<String>,
    title: Option<String>,
}

/// A list of projects that someone made.
#[derive(Debug, Deserialize)]
pub(crate) struct FullCollection {
    pub(crate) name: String,
    pub(crate) description: Option<String>,
    /// Their IDs.
    pub(crate) projects: Vec<String>,
}

#[derive(Debug, Deserialize)]
pub(super) struct Changelog {
    pub(super) changelog: Option<String>,
}

/// The hashes of a file, here and in modpacks.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct Hashes {
    pub(crate) sha1: String,
    pub(crate) sha512: String,
}

impl FullProject {
    /// What the project is for Forb.
    pub(super) fn kind(&self) -> ProjectKind {
        let is_only_a_pack = self.loaders.iter().all(|it| it == "datapack");
        match self.project_type.as_str() {
            "modpack" => ProjectKind::Modpack,
            "resourcepack" => ProjectKind::ResourcePack,
            "shader" => ProjectKind::Shader,
            // Modrinth calls data packs mods too.
            "mod" if is_only_a_pack && !self.loaders.is_empty() => ProjectKind::DataPack,
            _ => ProjectKind::Mod,
        }
    }

    /// The project as a search result.
    pub(super) fn into_project(self) -> Project {
        let kind = self.kind();
        let slug = self.slug.unwrap_or_else(|| self.id.clone());
        Project {
            platform: Platform::Modrinth,
            kind,
            page: format!("https://modrinth.com/{}/{slug}", kind_name(kind)),
            id: self.id,
            name: self.title,
            summary: self.description,
            author: String::new(),
            downloads: self.downloads,
            icon: self.icon_url.filter(|it| !it.is_empty()),
        }
    }

    /// The project with its long description, links and pictures.
    pub(super) fn into_page(self) -> ProjectPage {
        let links = [
            (LinkKind::Issues, self.issues_url),
            (LinkKind::Source, self.source_url),
            (LinkKind::Wiki, self.wiki_url),
            (LinkKind::Discord, self.discord_url),
        ];
        let support = self
            .donation_urls
            .into_iter()
            .map(|it| (LinkKind::Support, Some(it.url)));
        let links = links.into_iter().chain(support);
        let name = |it: License| if it.name.is_empty() { it.id } else { it.name };
        ProjectPage {
            text: PageText::Markdown(self.body),
            pictures: self
                .gallery
                .into_iter()
                .map(|picture| Picture {
                    full_url: picture.raw_url.unwrap_or_else(|| picture.url.clone()),
                    url: picture.url,
                    title: picture.title.filter(|it| !it.is_empty()),
                })
                .collect(),
            links: links.filter_map(|(kind, url)| Some((kind, url?))).collect(),
            license: self.license.map(name),
            updated: Some(self.updated.into()),
        }
    }
}

impl Hit {
    /// The hit as a search result.
    pub(super) fn into_project(self, kind: ProjectKind) -> Project {
        let slug = self.slug.unwrap_or_else(|| self.project_id.clone());
        Project {
            platform: Platform::Modrinth,
            kind,
            page: format!("https://modrinth.com/{}/{slug}", kind_name(kind)),
            id: self.project_id,
            name: self.title,
            summary: self.description,
            author: self.organization.unwrap_or(self.author),
            downloads: self.downloads,
            icon: self.icon_url.filter(|it| !it.is_empty()),
        }
    }
}

impl Version {
    /// The types of versions that are at least as stable as this one.
    pub(super) fn stable_enough(&self) -> &'static [&'static str] {
        let index = VERSION_TYPES.iter().position(|it| *it == self.version_type);
        &VERSION_TYPES[..=index.unwrap_or(VERSION_TYPES.len() - 1)]
    }

    /// The version as a release, or `None` if it has no file.
    pub(super) fn into_release(self, kind: ProjectKind) -> Option<Release> {
        let index = self.files.iter().position(|it| it.primary).unwrap_or(0);
        let file = self.files.into_iter().nth(index)?;
        let needs = self
            .dependencies
            .into_iter()
            .filter(|it| it.dependency_type == "required");

        Some(Release {
            file: ContentFile {
                path: kind.path_of(&file.filename),
                url: Some(file.url),
                page: None,
                mirrors: Vec::new(),
                sha1: file.hashes.sha1,
                hash: Hash::sha512(file.hashes.sha512),
                size: file.size,
                origin: Some(InstalledProject {
                    platform: Platform::Modrinth,
                    project: self.project_id,
                    version: self.id.clone(),
                }),
                off: false,
            },
            needs: needs
                .map(|dependency| Need {
                    platform: Platform::Modrinth,
                    project: dependency.project_id,
                    version: dependency.version_id,
                })
                .collect(),
            version: ProjectVersion {
                id: self.id,
                name: self.version_number,
                released: Some(self.date_published.into()),
                stable: self.version_type == RELEASE,
                game_versions: self.game_versions,
                loaders: self
                    .loaders
                    .iter()
                    .filter_map(|it| LoaderKind::from_id(it))
                    .collect(),
            },
        })
    }
}

/// What Modrinth calls a version that's neither a beta nor an alpha.
pub(super) const RELEASE: &str = "release";
/// What Modrinth calls a beta.
pub(super) const BETA: &str = "beta";
/// What Modrinth calls the types of versions, the most stable one first.
pub(super) const VERSION_TYPES: [&str; 3] = [RELEASE, BETA, "alpha"];

/// What Modrinth calls a kind of project.
pub(super) fn kind_name(kind: ProjectKind) -> &'static str {
    match kind {
        ProjectKind::Mod => "mod",
        ProjectKind::Modpack => "modpack",
        ProjectKind::ResourcePack => "resourcepack",
        ProjectKind::Shader => "shader",
        ProjectKind::DataPack => "datapack",
    }
}
