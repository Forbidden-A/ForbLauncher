//! Collections: lists of projects that people make on Modrinth.

use super::{Platform, Project};
use crate::{Forb, ForbError, ForbResult, InstanceId};

/// A list of projects that someone made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Collection {
    pub name: String,
    pub description: Option<String>,
    /// Sorted by name.
    pub projects: Vec<Project>,
}

/// How long Modrinth's IDs are.
const ID_LENGTH: usize = 8;

/// The ID in the link of a collection on Modrinth, once it's typed to the end.
pub fn collection_id(link: &str) -> Option<&str> {
    let link = link.trim();
    let link = link.strip_prefix("https://").unwrap_or(link);
    let link = link.strip_prefix("www.").unwrap_or(link);
    let id = link
        .strip_prefix("modrinth.com/collection/")?
        .split(['/', '?', '#'])
        .next()?;
    let is_id = id.len() >= ID_LENGTH && id.bytes().all(|it| it.is_ascii_alphanumeric());
    is_id.then_some(id)
}

impl Forb {
    /// The public collection that a link leads to.
    pub async fn collection_from_link(&self, link: &str) -> ForbResult<Collection> {
        let not_one = || ForbError::NotACollection(link.trim().into());
        let id = collection_id(link).ok_or_else(not_one)?;
        let found = self.modrinth_collection(id).await?.ok_or_else(not_one)?;
        let mut projects = self.projects(Platform::Modrinth, &found.projects).await?;
        projects.sort_by_key(|it| it.name.to_lowercase());
        Ok(Collection {
            name: found.name,
            description: found.description.filter(|it| !it.trim().is_empty()),
            projects,
        })
    }

    /// Installs everything in a collection that an instance doesn't have, failing at the
    /// end if something doesn't fit.
    pub async fn install_collection(
        &self,
        id: &InstanceId,
        collection: &Collection,
    ) -> ForbResult<()> {
        self.install_projects(id, &collection.name, &collection.projects)
            .await
    }
}

#[cfg(test)]
mod test_collection {
    use super::collection_id;

    #[test]
    fn reads_links() {
        for (link, id) in [
            (
                " https://modrinth.com/collection/1RZ9MEOY ",
                Some("1RZ9MEOY"),
            ),
            (
                "www.modrinth.com/collection/1RZ9MEOY/?x=1",
                Some("1RZ9MEOY"),
            ),
            ("modrinth.com/collection/1RZ9", None),
            ("modrinth.com/collection/", None),
            ("https://modrinth.com/collection/a%20b", None),
            ("https://modrinth.com/mod/sodium", None),
            ("sodium", None),
        ] {
            assert_eq!(collection_id(link), id, "{link}");
        }
    }
}
