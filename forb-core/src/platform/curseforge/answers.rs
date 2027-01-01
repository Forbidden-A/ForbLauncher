//! What CurseForge answers, and what that is for Forb.

use chrono::{DateTime, Utc};
use serde::Deserialize;

use super::super::{
    ContentFile, InstalledProject, LinkKind, Need, PageText, Picture, Platform, Project,
    ProjectKind, ProjectPage, ProjectVersion, Release,
};
use crate::{ForbError, ForbResult, Hash, LoaderKind};

/// How stable a file is, where less stable types have higher numbers.
pub(super) const RELEASE: u32 = 1;
pub(super) const BETA: u32 = 2;
pub(super) const ALPHA: u32 = 3;

/// What a file has to do with another project.
pub(super) const OPTIONAL: u32 = 2;
const REQUIRED: u32 = 3;

/// CurseForge's number for hashes with SHA-1.
const SHA1: u32 = 1;

/// What almost every answer is wrapped in.
#[derive(Debug, Deserialize)]
pub(super) struct Answer<T> {
    pub(super) data: T,
}

/// A part of a longer list.
#[derive(Debug, Deserialize)]
pub(super) struct Listed<T> {
    pub(super) data: Vec<T>,
    pub(super) pagination: Pagination,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Pagination {
    pub(super) total_count: usize,
}

#[derive(Debug, Deserialize)]
pub(super) struct CategoryAnswer {
    pub(super) id: u32,
    pub(super) name: String,
}

/// The files that some fingerprints belong to.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Matches {
    #[serde(default)]
    pub(super) exact_matches: Vec<Match>,
}

#[derive(Debug, Deserialize)]
pub(super) struct Match {
    pub(super) file: File,
}

/// A project of any kind.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Mod {
    pub(super) id: u64,
    name: String,
    summary: String,
    pub(super) links: Links,
    #[serde(default)]
    authors: Vec<Author>,
    logo: Option<Asset>,
    download_count: f64,
    pub(super) class_id: Option<u32>,
    /// The newest file for each version of Minecraft, mod loader and release type.
    #[serde(default)]
    latest_files_indexes: Vec<LatestFile>,
    #[serde(default)]
    screenshots: Vec<Asset>,
    date_modified: Option<DateTime<Utc>>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Links {
    pub(super) website_url: String,
    wiki_url: Option<String>,
    issues_url: Option<String>,
    source_url: Option<String>,
}

#[derive(Debug, Deserialize)]
struct Author {
    name: String,
}

/// A picture.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Asset {
    title: Option<String>,
    thumbnail_url: Option<String>,
    url: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LatestFile {
    game_version: String,
    file_id: u64,
    release_type: u32,
    mod_loader: Option<u32>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct File {
    pub(super) id: u64,
    pub(super) mod_id: u64,
    display_name: String,
    file_name: String,
    pub(super) release_type: u32,
    pub(super) file_date: DateTime<Utc>,
    pub(super) file_length: u64,
    /// `None` if the author forbids downloads by other apps.
    download_url: Option<String>,
    #[serde(default)]
    hashes: Vec<FileHash>,
    /// Versions of Minecraft, mod loaders and more, all mixed.
    #[serde(default)]
    game_versions: Vec<String>,
    #[serde(default)]
    pub(super) dependencies: Vec<Dependency>,
    is_server_pack: Option<bool>,
}

#[derive(Debug, Deserialize)]
struct FileHash {
    value: String,
    algo: u32,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Dependency {
    pub(super) mod_id: u64,
    pub(super) relation_type: u32,
}

/// The number of a kind of project.
pub(super) fn class_of(kind: ProjectKind) -> u32 {
    match kind {
        ProjectKind::Mod => 6,
        ProjectKind::Modpack => 4471,
        ProjectKind::ResourcePack => 12,
        ProjectKind::Shader => 6552,
        ProjectKind::DataPack => 6945,
    }
}

/// The kind of project in a class, which is a mod if Forb doesn't know it.
pub(super) fn kind_of(class: Option<u32>) -> ProjectKind {
    ProjectKind::ALL
        .into_iter()
        .find(|it| Some(class_of(*it)) == class)
        .unwrap_or(ProjectKind::Mod)
}

/// CurseForge's number for a mod loader.
pub(super) fn number_of(loader: LoaderKind) -> u32 {
    match loader {
        LoaderKind::Forge => 1,
        LoaderKind::Fabric => 4,
        LoaderKind::Quilt => 5,
        LoaderKind::NeoForge => 6,
    }
}

/// The mod loaders whose mods run on `loader`.
pub(super) fn numbers_of(loader: LoaderKind) -> Vec<u32> {
    match loader {
        LoaderKind::Quilt => vec![number_of(LoaderKind::Quilt), number_of(LoaderKind::Fabric)],
        loader => vec![number_of(loader)],
    }
}

/// `text`, unless it's empty.
fn filled(text: Option<String>) -> Option<String> {
    text.filter(|it| !it.is_empty())
}

impl Mod {
    /// The newest file that fits and is at least as stable as `release_type`, since newer
    /// files have higher numbers.
    pub(super) fn newest_file(
        &self,
        version_id: &str,
        loader: Option<LoaderKind>,
        release_type: u32,
    ) -> Option<u64> {
        /// What works with every mod loader.
        const ANY: u32 = 0;

        let loaders = loader.map(numbers_of);
        let runs = |number: u32| {
            let loaders = loaders.as_ref();
            number == ANY || loaders.is_none_or(|it| it.contains(&number))
        };
        let fitting = self.latest_files_indexes.iter().filter(|file| {
            file.game_version == version_id
                // Resource packs and shaders have none.
                && file.mod_loader.is_none_or(runs)
                && file.release_type <= release_type
        });
        fitting.map(|it| it.file_id).max()
    }

    /// The mod as a search result.
    pub(super) fn into_project(self, kind: ProjectKind) -> Project {
        let author = self.authors.into_iter().next();
        Project {
            platform: Platform::CurseForge,
            kind,
            id: self.id.to_string(),
            name: self.name,
            summary: self.summary,
            author: author.map(|it| it.name).unwrap_or_default(),
            downloads: self.download_count as u64,
            icon: self
                .logo
                .and_then(|it| filled(it.thumbnail_url).or(filled(it.url))),
            page: self.links.website_url,
        }
    }

    /// The mod with its long description, links and pictures.
    pub(super) fn into_page(self, text: String) -> ProjectPage {
        let links = [
            (LinkKind::Issues, self.links.issues_url),
            (LinkKind::Source, self.links.source_url),
            (LinkKind::Wiki, self.links.wiki_url),
        ];
        let pictures = self.screenshots.into_iter().filter_map(|screenshot| {
            let full_url = filled(screenshot.url)?;
            Some(Picture {
                url: filled(screenshot.thumbnail_url).unwrap_or_else(|| full_url.clone()),
                full_url,
                title: filled(screenshot.title),
            })
        });
        ProjectPage {
            text: PageText::Html(text),
            pictures: pictures.collect(),
            links: links
                .into_iter()
                .filter_map(|(kind, url)| Some((kind, filled(url)?)))
                .collect(),
            license: None,
            updated: self.date_modified.map(Into::into),
        }
    }
}

impl File {
    /// Whether it's for players and not for servers.
    pub(super) fn is_for_players(&self) -> bool {
        self.is_server_pack != Some(true)
    }

    /// The mod loaders that the file works with.
    fn loaders(&self) -> Vec<LoaderKind> {
        let names = self.game_versions.iter();
        names.filter_map(|it| LoaderKind::from_id(it)).collect()
    }

    /// Whether it runs on `loader`, as far as its author says.
    pub(super) fn runs_on(&self, loader: LoaderKind) -> bool {
        let (own, wanted) = (self.loaders(), numbers_of(loader));
        own.is_empty() || own.iter().any(|it| wanted.contains(&number_of(*it)))
    }

    /// The file's SHA-1, if CurseForge has one.
    pub(super) fn sha1(&self) -> Option<String> {
        let sha1 = self.hashes.iter().find(|it| it.algo == SHA1)?;
        Some(sha1.value.to_lowercase())
    }

    /// Where the file is from, for the instance's record.
    pub(super) fn origin(&self) -> InstalledProject {
        InstalledProject {
            platform: Platform::CurseForge,
            project: self.mod_id.to_string(),
            version: self.id.to_string(),
        }
    }

    /// What the file is for Forb, where `page` is the one of its project, failing without a
    /// hash since nothing else says whether the right file arrived.
    pub(super) fn into_release(self, kind: ProjectKind, page: Option<&str>) -> ForbResult<Release> {
        let loaders = self.loaders();
        let Some(sha1) = self.sha1() else {
            let name = self.file_name;
            return Err(ForbError::BrokenPack(format!("'{name}' has no hash")));
        };
        let origin = self.origin();
        let needs = self
            .dependencies
            .into_iter()
            .filter(|it| it.relation_type == REQUIRED);
        let is_version = |it: &String| it.starts_with(|c: char| c.is_ascii_digit());

        Ok(Release {
            file: ContentFile {
                path: kind.path_of(&self.file_name),
                url: filled(self.download_url),
                page: page.map(|it| format!("{it}/download/{}", self.id)),
                mirrors: Vec::new(),
                hash: Hash::sha1(&sha1),
                sha1,
                size: self.file_length,
                origin: Some(origin),
                off: false,
            },
            needs: needs
                .map(|dependency| Need {
                    platform: Platform::CurseForge,
                    project: Some(dependency.mod_id.to_string()),
                    version: None,
                })
                .collect(),
            version: ProjectVersion {
                id: self.id.to_string(),
                name: self.display_name,
                released: Some(self.file_date.into()),
                stable: self.release_type == RELEASE,
                loaders,
                game_versions: self.game_versions.into_iter().filter(is_version).collect(),
            },
        })
    }
}
