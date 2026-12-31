//! Which version of Minecraft an instance plays, and with which mod loader.

use tracing::{info, warn};

use super::config::with_version;
use crate::{
    Follows, Forb, ForbError, ForbResult, Instance, InstanceId, Loader, LoaderKind, LoaderVersion,
};

impl Forb {
    /// Moves the instance to another version of Minecraft or mod loader, once everything it
    /// needs is downloaded, failing while a game runs in it.
    pub async fn change_version(
        &self,
        id: &InstanceId,
        version_id: &str,
        loader: Option<&Loader>,
    ) -> ForbResult<()> {
        let folder = self.find_instance(id).await?.game_folder();
        let settings = self.merged_settings(id).await?;
        self.prepare(version_id, loader, &settings).await?;
        // Only looks and changes nothing.
        blocking::unblock(move || folder.while_unused(|| Ok(()))).await?;
        self.change_config(id, |text| with_version(text, version_id, loader))
            .await?;
        info!("'{id}' plays {version_id} now");
        Ok(())
    }

    /// The mod loader in the version that Forb would choose for `version_id`, or `None` if it has
    /// none for that.
    pub async fn best_loader(
        &self,
        kind: LoaderKind,
        version_id: &str,
    ) -> ForbResult<Option<Loader>> {
        let versions = self.loader_versions(kind, version_id).await?;
        let index = LoaderVersion::best(&versions);
        let best = index.and_then(|it| versions.into_iter().nth(it));
        Ok(best.map(|it| Loader {
            kind,
            version: it.version,
        }))
    }

    /// Moves an instance that follows the newest version to it, returning the instance as it is
    /// then, or unchanged if that version or its mod loader can't be found or a game runs, failing
    /// if a download does.
    pub(crate) async fn newest_version_of(&self, instance: Instance) -> ForbResult<Instance> {
        let Some(follows) = instance.follows else {
            return Ok(instance);
        };
        let versions = match self.game_versions().await {
            Ok(versions) => versions,
            Err(error) => {
                warn!("can't look for a newer version: {error}");
                return Ok(instance);
            }
        };
        let newest = match follows {
            Follows::Releases => versions.latest_release,
            Follows::Snapshots => versions.latest_snapshot,
        };
        if newest == instance.version_id {
            return Ok(instance);
        }

        let loader = match &instance.loader {
            Some(loader) => match self.best_loader(loader.kind, &newest).await {
                Ok(Some(loader)) => Some(loader),
                _ => {
                    info!("{} isn't there for {newest} yet", loader.kind);
                    return Ok(instance);
                }
            },
            None => None,
        };
        let change = self.change_version(&instance.id, &newest, loader.as_ref());
        if let Err(error) = change.await {
            // Another account plays next to it with the same mods.
            if matches!(error, ForbError::InstanceInUse(_)) {
                info!("'{}' stays at its version for now", instance.folder);
                return Ok(instance);
            }
            return Err(error);
        }
        self.find_instance(&instance.id).await
    }
}
