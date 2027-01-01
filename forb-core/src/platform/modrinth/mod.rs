//! Modrinth's API: <https://docs.modrinth.com/api/>.

mod answers;
mod by_hash;
#[cfg(test)]
mod test_modrinth;

use serde::de::DeserializeOwned;
use std::mem;

use serde_json::json;

use super::{
    Category, FoundProjects, PAGE_SIZE, PageText, Project, ProjectKind, ProjectPage, ProjectSearch,
    ProjectSort, Release, encoded,
};
use crate::{Forb, ForbError, ForbResult, LoaderKind, NetworkError, http::ApiBody};
use answers::{
    CategoryTag, Changelog, FullCollection, FullProject, SearchAnswer, Version, kind_name,
};

pub(crate) use answers::Hashes;

/// The mod loaders whose mods run on `loader`.
fn names_of(loader: LoaderKind) -> Vec<&'static str> {
    match loader {
        LoaderKind::Quilt => vec![LoaderKind::Quilt.id(), LoaderKind::Fabric.id()],
        loader => vec![loader.id()],
    }
}

/// The part of the address that says what to look for.
fn query(search: &ProjectSearch) -> String {
    let mut facets = vec![vec![format!("project_type:{}", kind_name(search.kind))]];
    if let Some(version) = &search.version_id {
        facets.push(vec![format!("versions:{version}")]);
    }
    if matches!(search.kind, ProjectKind::Mod | ProjectKind::Modpack) {
        let loader_names = match search.loader {
            // Unlike a mod, a modpack for another loader brings that one along.
            Some(loader) if search.kind == ProjectKind::Mod => names_of(loader),
            Some(loader) => vec![loader.id()],
            None => LoaderKind::ALL.map(LoaderKind::id).to_vec(),
        };
        let wanted = loader_names
            .into_iter()
            .map(|it| format!("categories:{it}"));
        facets.push(wanted.collect());
    }

    let categories = search.categories.iter();
    facets.extend(categories.map(|it| vec![format!("categories:{it}")]));

    let index = match search.sort {
        ProjectSort::Best if search.text.is_empty() => "downloads",
        ProjectSort::Best => "relevance",
        ProjectSort::Downloads => "downloads",
        ProjectSort::Updated => "updated",
        ProjectSort::Newest => "newest",
    };
    format!(
        "query={}&facets={}&index={index}&offset={}&limit={PAGE_SIZE}",
        encoded(&search.text),
        encoded(&json!(facets).to_string()),
        search.skip,
    )
}

impl Forb {
    /// Gets what Modrinth's API has at `path`.
    async fn modrinth<T: DeserializeOwned>(&self, path: &str) -> ForbResult<T> {
        let origin = format!("{}/{path}", self.inner.platforms.api.0);
        self.inner.network.ask_json(origin, ApiBody::None).await
    }

    /// Gets everything with these IDs, where `path` is what Modrinth calls that, e.g.,
    /// "projects".
    async fn modrinth_all<T: DeserializeOwned>(
        &self,
        path: &str,
        ids: &[String],
    ) -> ForbResult<Vec<T>> {
        /// More would make the address too long.
        const MOST: usize = 100;

        let mut found = Vec::new();
        for ids in ids.chunks(MOST) {
            let ids = encoded(&json!(ids).to_string());
            let some: Vec<T> = self.modrinth(&format!("{path}?ids={ids}")).await?;
            found.extend(some);
        }
        Ok(found)
    }

    /// The projects that a search finds.
    pub(super) async fn search_modrinth(
        &self,
        search: &ProjectSearch,
    ) -> ForbResult<FoundProjects> {
        let answer: SearchAnswer = self.modrinth(&format!("search?{}", query(search))).await?;
        let hits = answer.hits.into_iter();
        let next = search.skip + PAGE_SIZE;
        Ok(FoundProjects {
            next: (answer.total_hits > next).then_some(next),
            projects: hits.map(|it| it.into_project(search.kind)).collect(),
        })
    }

    /// The categories for a kind of project.
    pub(super) async fn modrinth_categories(&self, kind: ProjectKind) -> ForbResult<Vec<Category>> {
        let tags: Vec<CategoryTag> = self.modrinth("tag/category").await?;
        // Data packs have the categories of mods.
        let wanted = match kind {
            ProjectKind::DataPack => "mod",
            kind => kind_name(kind),
        };
        let tags = tags
            .into_iter()
            .filter(|it| it.project_type == wanted)
            .map(|tag| {
                let mut name = tag.name.replace('-', " ");
                if let Some(first) = name.get_mut(..1) {
                    first.make_ascii_uppercase();
                }
                Category { id: tag.name, name }
            });
        Ok(tags.collect())
    }

    /// A project's page with its description.
    pub(super) async fn modrinth_page(&self, project: &str) -> ForbResult<ProjectPage> {
        let path = format!("project/{}", encoded(project));
        let project: FullProject = self.modrinth(&path).await?;
        Ok(project.into_page())
    }

    /// What's new in a version.
    pub(super) async fn modrinth_changelog(&self, version: &str) -> ForbResult<PageText> {
        let path = format!("version/{}", encoded(version));
        let version: Changelog = self.modrinth(&path).await?;
        Ok(PageText::Markdown(version.changelog.unwrap_or_default()))
    }

    /// Projects by their IDs, or by the names in their addresses.
    pub(super) async fn modrinth_projects(&self, ids: &[String]) -> ForbResult<Vec<Project>> {
        let projects = self.full_projects(ids).await?.into_iter();
        Ok(projects.map(FullProject::into_project).collect())
    }

    /// The ones of these projects that have something for this version.
    pub(super) async fn modrinth_fitting(
        &self,
        ids: &[String],
        version_id: &str,
        loader: LoaderKind,
    ) -> ForbResult<Vec<Project>> {
        let loaders = names_of(loader);
        let fitting = self
            .full_projects(ids)
            .await?
            .into_iter()
            .filter(|project| {
                project.game_versions.iter().any(|it| it == version_id)
                    && project
                        .loaders
                        .iter()
                        .any(|it| loaders.contains(&it.as_str()))
            });
        Ok(fitting.map(FullProject::into_project).collect())
    }

    /// Projects with the addresses where their makers take money, if there are any.
    pub(super) async fn modrinth_support(
        &self,
        ids: &[String],
    ) -> ForbResult<Vec<(Project, Vec<String>)>> {
        let projects = self.full_projects(ids).await?.into_iter().map(|mut it| {
            let links = mem::take(&mut it.donation_urls)
                .into_iter()
                .map(|it| it.url)
                .filter(|it| it.starts_with("https://"))
                .collect();
            (it.into_project(), links)
        });
        Ok(projects.collect())
    }

    /// Projects by their IDs, as Modrinth describes them.
    async fn full_projects(&self, ids: &[String]) -> ForbResult<Vec<FullProject>> {
        self.modrinth_all("projects", ids).await
    }

    /// A collection, or `None` if it's missing or private.
    pub(super) async fn modrinth_collection(&self, id: &str) -> ForbResult<Option<FullCollection>> {
        // Only the newer API has them.
        let api = self.inner.platforms.api.0.trim_end_matches("/v2");
        let origin = format!("{api}/v3/collection/{}", encoded(id));
        match self.inner.network.ask_json(origin, ApiBody::None).await {
            Err(ForbError::Network(NetworkError::BadStatus { status: 404, .. })) => Ok(None),
            found => found.map(Some),
        }
    }

    /// The releases of a project, newest first.
    pub(super) async fn modrinth_releases(
        &self,
        project: &str,
        kind: ProjectKind,
        version_id: Option<&str>,
        loader: Option<LoaderKind>,
    ) -> ForbResult<Vec<Release>> {
        let project = encoded(project);
        let mut path = format!("project/{project}/version?include_changelog=false");
        if let Some(version) = version_id {
            let versions = encoded(&json!([version]).to_string());
            path.push_str(&format!("&game_versions={versions}"));
        }
        if kind == ProjectKind::DataPack {
            let loaders = encoded(&json!(["datapack"]).to_string());
            path.push_str(&format!("&loaders={loaders}"));
        } else if let Some(loader) = loader {
            let loaders = encoded(&json!(names_of(loader)).to_string());
            path.push_str(&format!("&loaders={loaders}"));
        }
        let versions: Vec<Version> = self.modrinth(&path).await?;
        let releases = versions.into_iter().filter_map(|it| it.into_release(kind));
        Ok(releases.collect())
    }

    /// One version of a project, or `None` if it has no file.
    pub(super) async fn modrinth_release(
        &self,
        version: &str,
        kind: ProjectKind,
    ) -> ForbResult<Option<Release>> {
        let path = format!("version/{}", encoded(version));
        let version: Version = self.modrinth(&path).await?;
        Ok(version.into_release(kind))
    }
}
