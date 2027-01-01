//! Modrinth's format for modpacks:
//! <https://support.modrinth.com/en/articles/8802351-modrinth-modpack-format-mrpack>.

use std::collections::BTreeMap;

use serde::Deserialize;

use super::{PackContents, broken};
use crate::{
    ForbError, ForbResult, Hash, Loader, LoaderKind,
    http::host_of,
    platform::{ContentFile, InstalledProject, Platform, modrinth::Hashes},
};

/// The version of the format that Forb knows.
const FORMAT: u32 = 1;
/// The only places that packs on Modrinth can download from.
const HOSTS: [&str; 4] = [
    "cdn.modrinth.com",
    "github.com",
    "raw.githubusercontent.com",
    "gitlab.com",
];

/// `modrinth.index.json`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Index {
    format_version: u32,
    name: Option<String>,
    files: Vec<File>,
    dependencies: BTreeMap<String, String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct File {
    path: String,
    hashes: Hashes,
    env: Option<Sides>,
    downloads: Vec<String>,
    file_size: u64,
}

#[derive(Debug, Deserialize)]
struct Sides {
    client: Side,
}

#[derive(Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Side {
    Required,
    Optional,
    Unsupported,
}

/// Reads the text of a `modrinth.index.json`.
pub(super) fn read(text: &str) -> ForbResult<PackContents> {
    let index: Index = serde_json::from_str(text)?;
    if index.format_version != FORMAT {
        return Err(broken("a newer Modrinth made it"));
    }

    let mut version_id = None;
    let mut loader = None;
    for (name, version) in index.dependencies {
        if name == "minecraft" {
            version_id = Some(version);
            continue;
        }
        // "fabric-loader", but "neoforge".
        let name = name.strip_suffix("-loader").unwrap_or(&name);
        match LoaderKind::from_id(name) {
            Some(kind) => loader = Some(Loader { kind, version }),
            None => return Err(ForbError::UnsupportedLoader(name.into())),
        }
    }

    let files = index.files.into_iter().filter_map(File::into_content);
    Ok(PackContents {
        name: index.name,
        version_id: version_id.ok_or_else(|| broken("it has no version of Minecraft"))?,
        loader,
        memory_mb: None,
        listed_files: Vec::new(),
        files: files.collect::<ForbResult<_>>()?,
        overrides: vec!["overrides".into(), "client-overrides".into()],
    })
}

impl File {
    /// The file for an instance, or `None` if only servers need it.
    fn into_content(self) -> Option<ForbResult<ContentFile>> {
        let side = self.env.map(|it| it.client);
        if side == Some(Side::Unsupported) {
            return None;
        }

        let allowed = |url: &String| HOSTS.contains(&host_of(url).as_str());
        let mut urls = self.downloads.into_iter().filter(allowed);
        let Some(url) = urls.next() else {
            return Some(Err(broken(format!("'{}' has no safe download", self.path))));
        };
        Some(Ok(ContentFile {
            // Packs are off in the game until the player chooses them.
            off: side == Some(Side::Optional) && self.path.ends_with(".jar"),
            path: self.path,
            origin: origin(&url),
            url: Some(url),
            page: None,
            mirrors: urls.collect(),
            sha1: self.hashes.sha1,
            hash: Hash::sha512(self.hashes.sha512),
            size: self.file_size,
        }))
    }
}

/// The version of a project that a file from Modrinth belongs to, which its address says.
fn origin(url: &str) -> Option<InstalledProject> {
    let path = url.strip_prefix("https://cdn.modrinth.com/data/")?;
    let mut parts = path.split('/');
    let (project, versions, version) = (parts.next()?, parts.next()?, parts.next()?);
    (versions == "versions").then(|| InstalledProject {
        platform: Platform::Modrinth,
        project: project.into(),
        version: version.into(),
    })
}

#[cfg(test)]
mod test_mrpack {
    use super::read;
    use crate::{ForbError, LoaderKind};

    fn index(dependencies: &str, url: &str) -> String {
        format!(
            r#"{{"formatVersion":1,"game":"minecraft","versionId":"1","name":"a",
            "dependencies":{{{dependencies}}},"files":[
            {{"path":"mods/a.jar","hashes":{{"sha1":"a","sha512":"b"}},"fileSize":3,
              "downloads":["{url}"]}},
            {{"path":"mods/b.jar","hashes":{{"sha1":"c","sha512":"d"}},"fileSize":3,
              "env":{{"client":"optional","server":"unsupported"}},
              "downloads":["https://github.com/a/b.jar"]}},
            {{"path":"mods/c.jar","hashes":{{"sha1":"e","sha512":"f"}},"fileSize":3,
              "env":{{"client":"unsupported","server":"required"}},
              "downloads":["https://github.com/a/c.jar"]}}]}}"#
        )
    }

    #[test]
    fn reads_an_index() {
        let url = "https://cdn.modrinth.com/data/P7dR8mSH/versions/eWibLX0f/a.jar";
        let dependencies = r#""minecraft":"26.1.2","fabric-loader":"0.20.1""#;
        let pack = read(&index(dependencies, url)).unwrap();
        assert_eq!(pack.version_id, "26.1.2");
        assert_eq!(pack.loader.unwrap().kind, LoaderKind::Fabric);
        let off: Vec<_> = pack.files.iter().map(|it| it.off).collect();
        assert_eq!(off, [false, true]);
        let origin = pack.files[0].origin.as_ref().unwrap();
        assert_eq!(
            (&*origin.project, &*origin.version),
            ("P7dR8mSH", "eWibLX0f")
        );
        assert_eq!(pack.files[1].origin, None);
    }

    #[test]
    fn knows_every_safe_address() {
        let urls = r#"https://cdn.modrinth.com/a.jar","https://example.com/a.jar","https://github.com/a.jar"#;
        let pack = read(&index(r#""minecraft":"1""#, urls)).unwrap();
        let url = pack.files[0].url.as_deref();
        assert_eq!(url, Some("https://cdn.modrinth.com/a.jar"));
        assert_eq!(pack.files[0].mirrors, ["https://github.com/a.jar"]);
    }

    #[test]
    fn refuses_what_it_cannot_do() {
        let good = "https://cdn.modrinth.com/a.jar";
        let result = read(&index(r#""minecraft":"1","rift":"1""#, good));
        assert!(matches!(result, Err(ForbError::UnsupportedLoader(name)) if name == "rift"));
        for url in [
            "https://example.com/a.jar",
            "http://cdn.modrinth.com.evil.com/a.jar",
        ] {
            let result = read(&index(r#""minecraft":"1""#, url));
            assert!(matches!(result, Err(ForbError::BrokenPack(_))), "{url}");
        }
        assert!(read(&index("", good)).is_err());
    }
}
