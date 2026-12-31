//! CurseForge's API: <https://docs.curseforge.com/rest-api/>.
//!
//! Its terms forbid saving what it answers, so nothing is cached.

mod answers;
#[cfg(test)]
mod test_curseforge;

use std::{cmp::Reverse, collections::HashMap, fs, path::PathBuf};

use murmur2::murmur2;
use serde::de::DeserializeOwned;
use serde_json::json;
use tracing::warn;

use super::{
    Category, FoundProjects, InstalledProject, Newer, PAGE_SIZE, PageText, Project, ProjectKind,
    ProjectPage, ProjectSearch, ProjectSort, Release, encoded, upgrade::Ready,
};
use crate::{
    Channel, Forb, ForbError, ForbResult, LoaderKind, NetworkError,
    http::{ApiBody, ApiRequest, CURSEFORGE_HEADER},
};
use answers::{
    ALPHA, Answer, BETA, CategoryAnswer, File, Listed, Matches, Mod, OPTIONAL, RELEASE, class_of,
    kind_of, number_of, numbers_of,
};

/// Minecraft's number.
const GAME: u32 = 432;
/// How far into its results the API lets anyone look.
const MAX_RESULTS: usize = 10_000;

/// The part of the address that says what to look for.
fn query(search: &ProjectSearch) -> String {
    /// The API takes no more at once.
    const MAX_CATEGORIES: usize = 10;

    let sort = match search.sort {
        // By popularity.
        ProjectSort::Best => 2,
        ProjectSort::Updated => 3,
        ProjectSort::Downloads => 6,
        ProjectSort::Newest => 11,
    };
    let mut query = format!(
        "gameId={GAME}&classId={}&sortField={sort}&sortOrder=desc&index={}&pageSize={PAGE_SIZE}",
        class_of(search.kind),
        search.skip
    );
    let numbers = |numbers: Vec<u32>| encoded(&json!(numbers).to_string());
    let categories = search.categories.iter().filter_map(|it| it.parse().ok());
    let categories: Vec<_> = categories.take(MAX_CATEGORIES).collect();
    if !categories.is_empty() {
        query.push_str(&format!("&categoryIds={}", numbers(categories)));
    }
    if !search.text.is_empty() {
        query.push_str(&format!("&searchFilter={}", encoded(&search.text)));
    }
    if let Some(version) = &search.version_id {
        query.push_str(&format!("&gameVersion={}", encoded(version)));
    }
    let has_loader = matches!(search.kind, ProjectKind::Mod | ProjectKind::Modpack);
    if let Some(loader) = search.loader.filter(|_| has_loader) {
        query.push_str(&format!("&modLoaderTypes={}", numbers(numbers_of(loader))));
    }
    query
}

/// The kind of project that addresses on the website call `class`, e.g., "mc-mods".
pub(super) fn kind_in_link(class: &str) -> Option<ProjectKind> {
    ProjectKind::ALL
        .into_iter()
        .find(|it| class_name(*it) == class)
}

/// What addresses on the website call a kind of project.
pub(super) fn class_name(kind: ProjectKind) -> &'static str {
    match kind {
        ProjectKind::Mod => "mc-mods",
        ProjectKind::Modpack => "modpacks",
        ProjectKind::ResourcePack => "texture-packs",
        ProjectKind::Shader => "shaders",
        ProjectKind::DataPack => "data-packs",
    }
}

/// What CurseForge knows a file by, where whitespace doesn't count.
fn fingerprint(mut bytes: Vec<u8>) -> u32 {
    const SEED: u32 = 1;

    bytes.retain(|it| !matches!(it, b'\t' | b'\n' | b'\r' | b' '));
    murmur2(&bytes, SEED)
}

/// The IDs as numbers, without those that aren't any.
fn numbers(ids: &[String]) -> Vec<u64> {
    ids.iter().filter_map(|it| it.parse().ok()).collect()
}

/// An update and a beta that take the place of `file`, like in `Newer`.
fn newer_files(
    project: &Mod,
    file: &File,
    version_id: &str,
    loader: Option<LoaderKind>,
    channel: Channel,
) -> (Option<u64>, Option<u64>) {
    let release_type = match channel {
        Channel::Same => file.release_type,
        Channel::Release => RELEASE,
        Channel::Beta => BETA,
        Channel::Alpha => ALPHA,
    };
    let update = project
        .newest_file(version_id, loader, release_type)
        .filter(|it| *it > file.id);
    let is_stable = file.release_type == RELEASE && channel == Channel::Same;
    let beta = project
        .newest_file(version_id, loader, BETA)
        .filter(|it| is_stable && *it > update.unwrap_or(file.id));
    (update, beta)
}

/// What CurseForge answered, or nothing if it can't, so that Modrinth's part still counts.
fn or_nothing<T: Default>(answer: ForbResult<T>) -> T {
    answer.unwrap_or_else(|error| {
        warn!("leaving out what's from CurseForge: {error}");
        T::default()
    })
}

impl Forb {
    /// Whether there's a key for CurseForge, which nothing from there works without.
    pub fn has_curseforge_key(&self) -> bool {
        self.inner.network.curseforge_key().is_some()
    }

    /// Asks the API for something, failing without a key.
    async fn curseforge<T: DeserializeOwned>(&self, path: &str, body: ApiBody) -> ForbResult<T> {
        let Some(key) = self.inner.network.curseforge_key() else {
            return Err(ForbError::NoCurseForgeKey);
        };
        let origin = format!("{}/{path}", self.inner.platforms.curseforge.0);
        let request = ApiRequest {
            origin: origin.clone(),
            headers: vec![(CURSEFORGE_HEADER, key.expose().to_owned())],
            body,
        };
        let answer = self.inner.network.call(request).await?;
        match answer.status {
            200..300 => Ok(serde_json::from_str(&answer.body)?),
            401 | 403 => Err(ForbError::WrongCurseForgeKey),
            status => Err(NetworkError::BadStatus { origin, status }.into()),
        }
    }

    /// Everything with one of these numbers, which the API calls `name`, in any order.
    async fn curseforge_all<T: DeserializeOwned>(
        &self,
        path: &str,
        name: &str,
        ids: &[u64],
    ) -> ForbResult<Vec<T>> {
        /// Enough for most modpacks.
        const AT_ONCE: usize = 500;

        let mut found = Vec::new();
        for ids in ids.chunks(AT_ONCE) {
            let body = ApiBody::Json(json!({ name: ids }));
            let answer: Answer<Vec<T>> = self.curseforge(path, body).await?;
            found.extend(answer.data);
        }
        Ok(found)
    }

    /// The projects that a search finds.
    pub(super) async fn search_curseforge(
        &self,
        search: &ProjectSearch,
    ) -> ForbResult<FoundProjects> {
        let path = format!("mods/search?{}", query(search));
        let answer: Listed<Mod> = self.curseforge(&path, ApiBody::None).await?;
        let mods = answer.data.into_iter();
        let next = search.skip + PAGE_SIZE;
        let total = answer.pagination.total_count.min(MAX_RESULTS);
        Ok(FoundProjects {
            next: (total > next).then_some(next),
            projects: mods.map(|it| it.into_project(search.kind)).collect(),
        })
    }

    /// The categories for a kind of project, sorted by name.
    pub(super) async fn curseforge_categories(
        &self,
        kind: ProjectKind,
    ) -> ForbResult<Vec<Category>> {
        let path = format!("categories?gameId={GAME}&classId={}", class_of(kind));
        let answer: Answer<Vec<CategoryAnswer>> = self.curseforge(&path, ApiBody::None).await?;
        let categories = answer.data.into_iter().map(|category| Category {
            id: category.id.to_string(),
            name: category.name,
        });
        let mut categories: Vec<_> = categories.collect();
        categories.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(categories)
    }

    /// A project's page with its description.
    pub(super) async fn curseforge_page(&self, project: &str) -> ForbResult<ProjectPage> {
        let path = format!("mods/{}", encoded(project));
        let about: Answer<Mod> = self.curseforge(&path, ApiBody::None).await?;
        let path = format!("{path}/description");
        let text: Answer<String> = self.curseforge(&path, ApiBody::None).await?;
        Ok(about.data.into_page(text.data))
    }

    /// What's new in a file.
    pub(super) async fn curseforge_changelog(
        &self,
        project: &str,
        file: &str,
    ) -> ForbResult<PageText> {
        let (project, file) = (encoded(project), encoded(file));
        let path = format!("mods/{project}/files/{file}/changelog");
        let answer: Answer<String> = self.curseforge(&path, ApiBody::None).await?;
        Ok(PageText::Html(answer.data))
    }

    /// Projects by their IDs.
    pub(super) async fn curseforge_projects(&self, ids: &[String]) -> ForbResult<Vec<Project>> {
        let mods: Vec<Mod> = self.curseforge_all("mods", "modIds", &numbers(ids)).await?;
        let projects = mods.into_iter().map(|found| {
            let kind = kind_of(found.class_id);
            found.into_project(kind)
        });
        Ok(projects.collect())
    }

    /// The project of `kind` with this name in its address, e.g., "jei".
    pub(super) async fn curseforge_by_slug(
        &self,
        kind: ProjectKind,
        slug: &str,
    ) -> ForbResult<Option<Project>> {
        let (class, slug) = (class_of(kind), encoded(slug));
        let path = format!("mods/search?gameId={GAME}&classId={class}&slug={slug}");
        let answer: Listed<Mod> = self.curseforge(&path, ApiBody::None).await?;
        let found = answer.data.into_iter().next();
        Ok(found.map(|it| it.into_project(kind)))
    }

    /// The newest files of the project at the address `about` that fit `filters`.
    async fn listed_files(&self, about: &str, filters: &[String]) -> ForbResult<Vec<File>> {
        /// The most that the API lists at once.
        const AT_ONCE: usize = 50;
        /// Nobody scrolls further than this.
        const MOST: usize = 500;

        let filters = filters.concat();
        let mut files = Vec::new();
        for index in (0..MOST).step_by(AT_ONCE) {
            let path = format!("{about}/files?index={index}&pageSize={AT_ONCE}{filters}");
            let some: Listed<File> = self.curseforge(&path, ApiBody::None).await?;
            files.extend(some.data);
            if index + AT_ONCE >= some.pagination.total_count {
                break;
            }
        }
        Ok(files)
    }

    /// The releases of a project, newest first, without files that have no hash.
    pub(super) async fn curseforge_releases(
        &self,
        project: &str,
        kind: ProjectKind,
        version_id: Option<&str>,
        loader: Option<LoaderKind>,
    ) -> ForbResult<Vec<Release>> {
        let about = format!("mods/{}", encoded(project));
        let version = version_id.map(|it| format!("&gameVersion={}", encoded(it)));
        let mut filters = vec![version.unwrap_or_default()];
        // The API takes only one, and Quilt also runs the mods of Fabric.
        if let Some(loader) = loader.filter(|it| *it != LoaderKind::Quilt) {
            filters.push(format!("&modLoaderType={}", number_of(loader)));
        }
        let mut files = self.listed_files(&about, &filters).await?;
        if files.is_empty() && filters.len() > 1 {
            // Some authors don't say which mod loader their files are for.
            files = self.listed_files(&about, &filters[..1]).await?;
        }
        files.retain(|it| it.is_for_players() && loader.is_none_or(|loader| it.runs_on(loader)));
        files.sort_by_key(|it| Reverse(it.file_date));

        let about: Answer<Mod> = self.curseforge(&about, ApiBody::None).await?;
        let page = about.data.links.website_url;
        let releases = files
            .into_iter()
            .map(|it| it.into_release(kind, Some(&page)));
        Ok(releases.filter_map(ForbResult::ok).collect())
    }

    /// The files with these numbers, and their projects by number.
    async fn files_and_projects(&self, ids: &[u64]) -> ForbResult<(Vec<File>, HashMap<u64, Mod>)> {
        let files: Vec<File> = self.curseforge_all("mods/files", "fileIds", ids).await?;
        let mut projects: Vec<_> = files.iter().map(|it| it.mod_id).collect();
        projects.sort_unstable();
        projects.dedup();
        let projects: Vec<Mod> = self.curseforge_all("mods", "modIds", &projects).await?;
        let projects = projects.into_iter().map(|it| (it.id, it));
        Ok((files, projects.collect()))
    }

    /// The releases with these files, in any order.
    pub(super) async fn curseforge_files(&self, ids: &[u64]) -> ForbResult<Vec<Release>> {
        let (files, projects) = self.files_and_projects(ids).await?;
        let releases = files.into_iter().map(|file| {
            let project = projects.get(&file.mod_id);
            let kind = kind_of(project.and_then(|it| it.class_id));
            let page = project.map(|it| it.links.website_url.as_str());
            file.into_release(kind, page)
        });
        releases.collect()
    }

    /// The release with this file.
    pub(super) async fn curseforge_release(&self, file: &str) -> ForbResult<Option<Release>> {
        let Ok(file) = file.parse() else {
            return Ok(None);
        };
        Ok(self.curseforge_files(&[file]).await?.into_iter().next())
    }

    /// Where files on this computer are from, by their SHA-1 hashes, without the ones that
    /// CurseForge doesn't know.
    pub(super) async fn curseforge_origins(
        &self,
        paths: Vec<PathBuf>,
    ) -> ForbResult<HashMap<String, InstalledProject>> {
        if paths.is_empty() || !self.has_curseforge_key() {
            return Ok(HashMap::new());
        }
        let fingerprints = blocking::unblock(move || {
            let paths = paths.into_iter();
            let fingerprints = paths.map(|it| Ok(fingerprint(fs::read(it)?)));
            fingerprints.collect::<ForbResult<Vec<_>>>()
        });
        let body = ApiBody::Json(json!({ "fingerprints": fingerprints.await? }));
        let path = format!("fingerprints/{GAME}");
        let answer: Answer<Matches> = self.curseforge(&path, body).await?;
        let files = answer.data.exact_matches.into_iter().map(|it| it.file);
        // Other files can have the same fingerprint, but not the same hash.
        Ok(files
            .filter_map(|it| Some((it.sha1()?, it.origin())))
            .collect())
    }

    /// How many bytes these files have together.
    pub(super) async fn curseforge_size(&self, ids: &[u64]) -> ForbResult<u64> {
        let files: Vec<File> = self.curseforge_all("mods/files", "fileIds", ids).await?;
        Ok(files.iter().map(|it| it.file_length).sum())
    }

    /// Newer releases that fit, for each of these files that CurseForge knows.
    pub(super) async fn curseforge_updates(
        &self,
        files: &[String],
        version_id: &str,
        // What mods are for, or `None` for data packs.
        loader: Option<LoaderKind>,
        channel: Channel,
    ) -> HashMap<String, Newer> {
        if files.is_empty() || !self.has_curseforge_key() {
            return HashMap::new();
        }
        let newer = async {
            let (files, projects) = self.files_and_projects(&numbers(files)).await?;
            let newer: Vec<_> = files
                .iter()
                .map(|file| {
                    let project = projects.get(&file.mod_id);
                    let newer =
                        project.map(|it| newer_files(it, file, version_id, loader, channel));
                    (file.id, newer.unwrap_or_default())
                })
                .collect();
            let wanted = newer.iter().flat_map(|(_, (update, beta))| [update, beta]);
            let wanted: Vec<_> = wanted.flatten().copied().collect();
            let releases = if wanted.is_empty() {
                Vec::new()
            } else {
                self.curseforge_files(&wanted).await?
            };
            let find = |number: Option<u64>| {
                let id = number?.to_string();
                releases.iter().find(|it| it.version.id == id).cloned()
            };
            let newer = newer.into_iter().map(|(installed, (update, beta))| {
                let newer = Newer {
                    update: find(update),
                    beta: find(beta),
                };
                (installed.to_string(), newer)
            });
            Ok(newer.collect())
        };
        or_nothing(newer.await)
    }

    /// Which of these files have one for another version of Minecraft, and whether that's
    /// more than a test version.
    pub(super) async fn curseforge_ready(
        &self,
        files: &[String],
        version_id: &str,
        loader: LoaderKind,
    ) -> HashMap<String, Ready> {
        if files.is_empty() || !self.has_curseforge_key() {
            return HashMap::new();
        }
        let ready = async {
            let (files, projects) = self.files_and_projects(&numbers(files)).await?;
            let ready = files.iter().filter_map(|file| {
                let project = projects.get(&file.mod_id)?;
                let has = |types| {
                    project
                        .newest_file(version_id, Some(loader), types)
                        .is_some()
                };
                let ready = if has(RELEASE) {
                    Ready::Yes
                } else if has(ALPHA) {
                    Ready::OnlyTest
                } else {
                    Ready::No
                };
                Some((file.id.to_string(), ready))
            });
            Ok(ready.collect())
        };
        or_nothing(ready.await)
    }

    /// The projects that these files work better with, by the project of the file.
    pub(super) async fn curseforge_optional(&self, files: &[String]) -> Vec<(String, String)> {
        if files.is_empty() || !self.has_curseforge_key() {
            return Vec::new();
        }
        let ids = numbers(files);
        let files = self.curseforge_all("mods/files", "fileIds", &ids).await;
        let files: Vec<File> = or_nothing(files);
        let optional = files.iter().flat_map(|file| {
            let optional = file.dependencies.iter();
            let optional = optional.filter(|it| it.relation_type == OPTIONAL);
            optional.map(|it| (file.mod_id.to_string(), it.mod_id.to_string()))
        });
        optional.collect()
    }

    /// The ones of these projects that have something for this version.
    pub(super) async fn curseforge_fitting(
        &self,
        ids: &[String],
        version_id: &str,
        loader: LoaderKind,
    ) -> Vec<Project> {
        if ids.is_empty() || !self.has_curseforge_key() {
            return Vec::new();
        }
        let ids = numbers(ids);
        let projects = self.curseforge_all("mods", "modIds", &ids).await;
        let projects: Vec<Mod> = or_nothing(projects);
        projects
            .into_iter()
            .filter(|it| it.newest_file(version_id, Some(loader), ALPHA).is_some())
            .map(|found| {
                let kind = kind_of(found.class_id);
                found.into_project(kind)
            })
            .collect()
    }
}
