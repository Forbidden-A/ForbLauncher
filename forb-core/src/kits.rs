//! Starter kits, which are lists of mods for new instances in their newest versions that
//! fit.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use tracing::info;

use crate::{
    Collection, Forb, ForbError, ForbResult, InstanceId, Platform, Project, ProjectKind,
    if_there::IfThere, instance::name, write::write_safe,
};

const KITS_VERSION: u32 = 1;

/// Mods, resource packs and shaders to start with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Kit {
    pub name: String,
    projects: Vec<KitProject>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct KitProject {
    platform: Platform,
    kind: ProjectKind,
    id: String,
    name: String,
}

/// `kits.json`.
#[derive(Debug, Default, Serialize, Deserialize)]
struct KitsFile {
    version: u32,
    kits: Vec<Kit>,
}

impl Kit {
    /// The names of what's in it.
    pub fn projects(&self) -> Vec<&str> {
        self.projects.iter().map(|it| it.name.as_str()).collect()
    }
}

impl KitProject {
    /// The project as something to install, without what only its page shows.
    fn project(&self) -> Project {
        Project {
            platform: self.platform,
            kind: self.kind,
            id: self.id.clone(),
            name: self.name.clone(),
            summary: String::new(),
            author: String::new(),
            downloads: 0,
            icon: None,
            page: String::new(),
        }
    }
}

impl Forb {
    /// Every starter kit, sorted by name.
    pub async fn kits(&self) -> ForbResult<Vec<Kit>> {
        let Some(bytes) = async_fs::read(self.inner.dir.kits()).await.if_there()? else {
            return Ok(Vec::new());
        };
        let file: KitsFile = serde_json::from_slice(&bytes)?;
        if file.version > KITS_VERSION {
            return Err(ForbError::TooNew("kits.json".into()));
        }
        Ok(file.kits)
    }

    /// Saves the kits, sorted by name.
    async fn save_kits(&self, mut kits: Vec<Kit>) -> ForbResult<()> {
        kits.sort_by_key(|it| it.name.to_lowercase());
        let file = KitsFile {
            version: KITS_VERSION,
            kits,
        };
        let bytes = serde_json::to_vec_pretty(&file)?;
        write_safe(&self.inner.dir, &self.inner.dir.kits(), bytes).await
    }

    /// Makes a starter kit of what's in an instance, failing if there's one with this name
    /// that shouldn't be replaced.
    pub async fn save_kit(&self, id: &InstanceId, name: &str, replace: bool) -> ForbResult<Kit> {
        let name = name::checked(name)?;
        self.ensure_no_kit(name, replace).await?;
        let ids: BTreeSet<_> = self
            .installed_files(id)
            .await?
            .into_values()
            .map(|it| it.key())
            .collect();
        let found = self.projects_of(ids).await?;
        self.save_as_kit(name, found).await
    }

    /// Like `save_kit`, of a collection.
    pub async fn save_collection(&self, collection: &Collection, replace: bool) -> ForbResult<Kit> {
        let name = name::checked(&collection.name)?;
        self.ensure_no_kit(name, replace).await?;
        self.save_as_kit(name, collection.projects.clone()).await
    }

    /// Fails if there's a kit called `name`, unless the player wants to `replace` it.
    async fn ensure_no_kit(&self, name: &str, replace: bool) -> ForbResult<()> {
        if !replace && self.kits().await?.iter().any(|it| it.name == name) {
            return Err(ForbError::NameTaken(name.into()));
        }
        Ok(())
    }

    /// Saves `projects` as a kit, without what belongs to one world.
    async fn save_as_kit(&self, name: &str, projects: Vec<Project>) -> ForbResult<Kit> {
        let found = projects.into_iter();
        // Data packs and worlds belong to one world.
        let found = found.filter(|project| {
            let kinds = [
                ProjectKind::Mod,
                ProjectKind::ResourcePack,
                ProjectKind::Shader,
            ];
            kinds.contains(&project.kind)
        });
        let mut projects: Vec<_> = found
            .map(|project| KitProject {
                platform: project.platform,
                kind: project.kind,
                id: project.id,
                name: project.name,
            })
            .collect();
        if projects.is_empty() {
            return Err(ForbError::EmptyKit);
        }
        projects.sort_by_key(|it| it.name.to_lowercase());

        let name = name.to_owned();
        let kit = Kit { name, projects };
        let mut kits = self.kits().await?;
        kits.retain(|it| it.name != kit.name);
        kits.push(kit.clone());
        self.save_kits(kits).await?;
        info!("'{}' is a starter kit now", kit.name);
        Ok(kit)
    }

    /// Deletes a starter kit for good.
    pub async fn delete_kit(&self, name: &str) -> ForbResult<()> {
        let mut kits = self.kits().await?;
        kits.retain(|it| it.name != name);
        self.save_kits(kits).await?;
        info!("deleted the starter kit '{name}'");
        Ok(())
    }

    /// Installs what's in a kit, failing at the end if something doesn't fit this instance.
    pub async fn install_kit(&self, id: &InstanceId, kit: &Kit) -> ForbResult<()> {
        let projects: Vec<_> = kit.projects.iter().map(KitProject::project).collect();
        self.install_projects(id, &kit.name, &projects).await
    }
}

#[cfg(test)]
mod test_kits {
    use crate::testing::forb;
    use futures::executor::block_on;

    use super::{Kit, KitProject};
    use crate::{ForbError, Platform, ProjectKind};

    #[test]
    fn keeps_kits() {
        let (_root, forb) = forb();
        assert!(block_on(forb.kits()).unwrap().is_empty());

        let kit = |name: &str| Kit {
            name: name.into(),
            projects: vec![KitProject {
                platform: Platform::Modrinth,
                kind: ProjectKind::ResourcePack,
                id: "a".into(),
                name: "Zoom".into(),
            }],
        };
        block_on(forb.save_kits(vec![kit("b"), kit("A")])).unwrap();
        assert_eq!(block_on(forb.kits()).unwrap(), [kit("A"), kit("b")]);
        assert_eq!(kit("A").projects(), ["Zoom"]);
        let taken = block_on(forb.ensure_no_kit("A", false));
        assert!(matches!(taken, Err(ForbError::NameTaken(_))));
        block_on(forb.ensure_no_kit("A", true)).unwrap();
        block_on(forb.ensure_no_kit("C", false)).unwrap();
        block_on(forb.delete_kit("A")).unwrap();
        assert_eq!(block_on(forb.kits()).unwrap(), [kit("b")]);
    }
}
