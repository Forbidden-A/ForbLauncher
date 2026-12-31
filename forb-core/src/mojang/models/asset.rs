//! The list of a version's assets, e.g., sounds and languages.

use std::collections::HashMap;

use serde::Deserialize;

/// Contents of an asset index, i.e., every asset and the object it points to.
#[derive(Debug, Deserialize)]
pub(crate) struct AssetObjects {
    /// Objects by asset path, e.g., "minecraft/sounds/ambient/cave/cave1.ogg".
    pub(crate) objects: HashMap<String, AssetObject>,
    /// Whether the game looks for them by their names, like before 1.7.3.
    #[serde(default, rename = "virtual")]
    pub(crate) by_name: bool,
    /// Whether the game looks for them in its own folder, like before 1.6.
    #[serde(default)]
    pub(crate) map_to_resources: bool,
}

/// One asset file, named by its hash.
#[derive(Debug, Deserialize)]
pub(crate) struct AssetObject {
    /// Hash of the file, which several assets can share.
    pub(crate) hash: String,
    pub(crate) size: u64,
}
