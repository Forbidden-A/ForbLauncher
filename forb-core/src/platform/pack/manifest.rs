//! Modpacks with a `manifest.json` that bring all of their files.

use serde::Deserialize;
use serde_json::Value;

use super::{PackContents, broken};
use crate::{ForbError, ForbResult, Loader, LoaderKind};

#[derive(Debug, Deserialize)]
struct Manifest {
    name: Option<String>,
    minecraft: Minecraft,
    #[serde(default)]
    files: Vec<Value>,
    #[serde(default = "overrides")]
    overrides: String,
}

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

pub(super) fn read(text: &str) -> ForbResult<PackContents> {
    let manifest: Manifest = serde_json::from_str(text)?;
    if !manifest.files.is_empty() {
        return Err(ForbError::OnlyNumbers(manifest.files.len()));
    }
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
        version_id: minecraft.version,
        loader,
        memory_mb: minecraft.recommended_ram.filter(|it| *it > 0),
        files: Vec::new(),
        overrides: vec![manifest.overrides],
    })
}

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
    use super::read;
    use crate::{ForbError, LoaderKind};

    #[test]
    fn reads_a_manifest() {
        let pack = read(
            r#"{"minecraft":{"version":"1.21.1","recommendedRam":8192,
            "modLoaders":[{"id":"neoforge-21.1.200","primary":true}]},
            "files":[],
            "overrides":"stuff"}"#,
        )
        .unwrap();
        let loader = pack.loader.unwrap();
        assert_eq!(
            (loader.kind, &*loader.version),
            (LoaderKind::NeoForge, "21.1.200")
        );
        assert_eq!(pack.overrides, ["stuff"]);
        assert_eq!(pack.memory_mb, Some(8192));
    }

    #[test]
    fn refuses_a_list_of_numbers() {
        let result = read(
            r#"{"minecraft":{"version":"1.21.1"},
            "files":[{"projectID":1,"fileID":2,"required":true}]}"#,
        );
        assert!(matches!(result, Err(ForbError::OnlyNumbers(1))));
    }

    #[test]
    fn refuses_unknown_loaders() {
        let result =
            read(r#"{"minecraft":{"version":"1.13.2","modLoaders":[{"id":"rift-1.0.4"}]}}"#);
        assert!(matches!(result, Err(ForbError::UnsupportedLoader(name)) if name == "rift"));
    }
}
