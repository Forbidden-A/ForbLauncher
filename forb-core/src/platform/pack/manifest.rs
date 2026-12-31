//! CurseForge's format for modpacks, which lists numbers instead of files.

use serde::Deserialize;

use super::{ListedFile, PackContents, broken};
use crate::{ForbError, ForbResult, Loader, LoaderKind};

/// `manifest.json`.
#[derive(Debug, Deserialize)]
struct Manifest {
    name: Option<String>,
    minecraft: Minecraft,
    #[serde(default)]
    files: Vec<File>,
    #[serde(default = "overrides")]
    overrides: String,
}

/// The default name of the folder with a pack's own files.
fn overrides() -> String {
    "overrides".into()
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Minecraft {
    version: String,
    #[serde(default)]
    mod_loaders: Vec<ModLoader>,
    /// In MB.
    recommended_ram: Option<u32>,
}

#[derive(Debug, Deserialize)]
struct ModLoader {
    /// e.g., "neoforge-21.1.200".
    id: String,
    #[serde(default)]
    primary: bool,
}

#[derive(Debug, Deserialize)]
struct File {
    #[serde(rename = "fileID")]
    file_id: u64,
    #[serde(default = "yes")]
    required: bool,
}

/// The default for files that don't say whether they're required.
fn yes() -> bool {
    true
}

/// Reads the text of a `manifest.json`.
pub(super) fn read(text: &str) -> ForbResult<PackContents> {
    let manifest: Manifest = serde_json::from_str(text)?;
    let minecraft = manifest.minecraft;
    let loaders = &minecraft.mod_loaders;
    let loader = loaders
        .iter()
        .find(|it| it.primary)
        .or(loaders.first())
        .map(|it| loader_of(&it.id))
        .transpose()?;

    Ok(PackContents {
        name: manifest.name,
        // Some packs have a dot too many.
        version_id: minecraft.version.trim_end_matches('.').into(),
        loader,
        memory_mb: minecraft.recommended_ram.filter(|it| *it > 0),
        files: Vec::new(),
        listed_files: manifest
            .files
            .into_iter()
            .map(|file| ListedFile {
                id: file.file_id,
                on: file.required,
            })
            .collect(),
        overrides: vec![manifest.overrides],
    })
}

/// The mod loader in an ID like "forge-47.4.0".
fn loader_of(id: &str) -> ForbResult<Loader> {
    let Some((name, version)) = id.split_once('-') else {
        return Err(broken(format!("'{id}' isn't a mod loader")));
    };
    match LoaderKind::from_id(name) {
        Some(kind) => Ok(Loader {
            kind,
            version: version.into(),
        }),
        None => Err(ForbError::UnsupportedLoader(name.into())),
    }
}

#[cfg(test)]
mod test_manifest {
    use super::{super::ListedFile, read};
    use crate::{ForbError, LoaderKind};

    #[test]
    fn reads_a_manifest() {
        let pack = read(
            r#"{"minecraft":{"version":"1.21.1.","recommendedRam":8192,
            "modLoaders":[{"id":"neoforge-21.1.200","primary":true}]},
            "files":[{"projectID":1,"fileID":2,"required":true},
                     {"projectID":3,"fileID":4,"required":false},{"fileID":5}],
            "overrides":"stuff"}"#,
        )
        .unwrap();
        assert_eq!(pack.version_id, "1.21.1");
        let loader = pack.loader.unwrap();
        assert_eq!(
            (loader.kind, &*loader.version),
            (LoaderKind::NeoForge, "21.1.200")
        );
        let listed = |id, on| ListedFile { id, on };
        let expected = [listed(2, true), listed(4, false), listed(5, true)];
        assert_eq!(pack.listed_files, expected);
        assert_eq!(pack.overrides, ["stuff"]);
        assert_eq!(pack.memory_mb, Some(8192));
    }

    #[test]
    fn refuses_unknown_loaders() {
        let result =
            read(r#"{"minecraft":{"version":"1.13.2","modLoaders":[{"id":"rift-1.0.4"}]}}"#);
        assert!(matches!(result, Err(ForbError::UnsupportedLoader(name)) if name == "rift"));
    }
}
