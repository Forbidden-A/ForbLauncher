//! Questions about files that are there already, by their hashes.

use std::collections::HashMap;

use futures::try_join;
use serde_json::json;

use super::{
    super::{InstalledProject, Newer, PackFile, Platform, ProjectKind, upgrade::Ready},
    answers::{BETA, RELEASE, VERSION_TYPES, Version},
    names_of,
};
use crate::{Channel, Forb, ForbResult, LoaderKind, http::ApiBody};

impl Forb {
    /// The versions that the files with these SHA-1 hashes belong to.
    async fn versions_of(&self, sha1: &[String]) -> ForbResult<HashMap<String, Version>> {
        let origin = format!("{}/version_files", self.inner.platforms.api.0);
        let body = ApiBody::Json(json!({ "hashes": sha1, "algorithm": "sha1" }));
        self.inner.network.ask_json(origin, body).await
    }

    /// The newest version of one of `types` that fits, for each of these SHA-1 hashes.
    async fn newest_versions(
        &self,
        sha1: &[&String],
        version_id: &str,
        loader: Option<LoaderKind>,
        types: &[&str],
    ) -> ForbResult<HashMap<String, Version>> {
        if sha1.is_empty() {
            return Ok(HashMap::new());
        }

        let loaders = match loader {
            Some(loader) => {
                // Resource packs and shaders have these instead of a mod loader.
                let others = ["minecraft", "iris", "optifine", "canvas"];
                others.into_iter().chain(names_of(loader)).collect()
            }
            None => vec!["datapack"],
        };
        let body = ApiBody::Json(json!({
            "hashes": sha1,
            "algorithm": "sha1",
            "loaders": loaders,
            "game_versions": [version_id],
            "version_types": types,
        }));
        let origin = format!("{}/version_files/update", self.inner.platforms.api.0);
        self.inner.network.ask_json(origin, body).await
    }

    /// Newer releases that fit, for each of these SHA-1 hashes that Modrinth knows.
    pub(in crate::platform) async fn modrinth_updates(
        &self,
        sha1: &[String],
        version_id: &str,
        // What mods are for, or `None` for data packs.
        loader: Option<LoaderKind>,
        channel: Channel,
    ) -> ForbResult<HashMap<String, Newer>> {
        if sha1.is_empty() {
            return Ok(HashMap::new());
        }

        let installed = self.versions_of(sha1).await?;
        let mut by_types: HashMap<_, Vec<_>> = HashMap::new();
        for (sha1, version) in &installed {
            let types = match channel {
                Channel::Same => version.stable_enough(),
                Channel::Release => &VERSION_TYPES[..1],
                Channel::Beta => &VERSION_TYPES[..2],
                Channel::Alpha => &VERSION_TYPES[..],
            };
            by_types.entry(types).or_default().push(sha1);
        }
        let mut newest = HashMap::new();
        for (types, sha1) in &by_types {
            newest.extend(
                self.newest_versions(sha1, version_id, loader, types)
                    .await?,
            );
        }
        let stable = match channel {
            Channel::Same => by_types.remove(&[RELEASE][..]).unwrap_or_default(),
            _ => Vec::new(),
        };
        let mut betas = self
            .newest_versions(&stable, version_id, loader, &[BETA])
            .await?;

        let newer = installed.iter().map(|(sha1, old)| {
            let update = newest
                .remove(sha1)
                .filter(|it| it.date_published > old.date_published);
            let current = update.as_ref().unwrap_or(old).date_published;
            let beta = betas.remove(sha1).filter(|it| it.date_published > current);
            let newer = Newer {
                update: update.and_then(|it| it.into_release(ProjectKind::Mod)),
                beta: beta.and_then(|it| it.into_release(ProjectKind::Mod)),
            };
            (sha1.clone(), newer)
        });
        Ok(newer.collect())
    }

    /// Which of these SHA-1 hashes have a version for another version of Minecraft, and
    /// whether that's more than a test version.
    pub(in crate::platform) async fn modrinth_ready(
        &self,
        sha1: &[String],
        version_id: &str,
        loader: LoaderKind,
    ) -> ForbResult<HashMap<String, Ready>> {
        if sha1.is_empty() {
            return Ok(HashMap::new());
        }
        let known = self.versions_of(sha1).await?;
        let sha1: Vec<_> = known.keys().collect();
        let (stable, any) = try_join!(
            self.newest_versions(&sha1, version_id, Some(loader), &VERSION_TYPES[..1]),
            self.newest_versions(&sha1, version_id, Some(loader), &VERSION_TYPES),
        )?;
        let ready = known.keys().map(|sha1| {
            let ready = if stable.contains_key(sha1) {
                Ready::Yes
            } else if any.contains_key(sha1) {
                Ready::OnlyTest
            } else {
                Ready::No
            };
            (sha1.clone(), ready)
        });
        Ok(ready.collect())
    }

    /// The projects that these versions work better with, by the project of the version.
    pub(crate) async fn modrinth_optional(
        &self,
        versions: &[String],
    ) -> ForbResult<Vec<(String, String)>> {
        let versions: Vec<Version> = self.modrinth_all("versions", versions).await?;
        let mut found = Vec::new();
        for version in versions {
            let optional = version
                .dependencies
                .into_iter()
                .filter(|it| it.dependency_type == "optional")
                .filter_map(|it| it.project_id);
            found.extend(optional.map(|it| (version.project_id.clone(), it)));
        }
        Ok(found)
    }

    /// The files with these SHA-1 hashes that everyone can download from Modrinth.
    pub(crate) async fn modrinth_pack_files(
        &self,
        sha1: &[String],
    ) -> ForbResult<HashMap<String, PackFile>> {
        if sha1.is_empty() {
            return Ok(HashMap::new());
        }
        let files = self
            .versions_of(sha1)
            .await?
            .into_iter()
            .filter_map(|(sha1, version)| {
                let found_file = version
                    .files
                    .into_iter()
                    .find(|it| it.hashes.sha1 == sha1)?;
                let file = PackFile {
                    url: found_file.url,
                    sha1: found_file.hashes.sha1,
                    sha512: found_file.hashes.sha512,
                    size: found_file.size,
                };
                Some((sha1, file))
            });
        Ok(files.collect())
    }

    /// Which projects the files with these SHA-1 hashes belong to.
    pub(crate) async fn modrinth_origins(
        &self,
        sha1: &[String],
    ) -> ForbResult<HashMap<String, InstalledProject>> {
        let found = self.versions_of(sha1).await?;
        let origins = found.into_iter().map(|(sha1, version)| {
            let origin = InstalledProject {
                platform: Platform::Modrinth,
                project: version.project_id,
                version: version.id,
            };
            (sha1, origin)
        });
        Ok(origins.collect())
    }
}
