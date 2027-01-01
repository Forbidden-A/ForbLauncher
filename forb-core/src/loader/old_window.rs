//! Starts versions before 1.6 on macOS in a window of LWJGL instead of Java's, with
//! <https://github.com/MCPHackers/LaunchWrapper> and the files from
//! <https://github.com/MCPHackers/BetterJSONs>.

use crate::{
    loader::{
        maven::MavenId,
        profile::{LoaderLibrary, LoaderProfile},
    },
    mojang::models::{OsName, Platform, VersionJson, VersionKind},
};

/// The class that Mojang starts these versions with.
const MOJANGS_CLASS: &str = "net.minecraft.launchwrapper.Launch";
/// The class that takes its place.
const MAIN_CLASS: &str = "org.mcphackers.launchwrapper.Launch";
/// How the libraries that only Mojang's own wrapper needs start.
const NOT_NEEDED: [&str; 2] = ["net.minecraft:launchwrapper:", "org.ow2.asm:asm-all:"];
/// The libraries of the new wrapper: their Maven coordinate, repository, SHA-1 and size.
const LIBRARIES: [(&str, &str, &str, u64); 5] = [
    (
        "org.mcphackers:launchwrapper:1.3.0",
        "https://maven.glass-launcher.net/releases",
        "5d4f06bd645be9b7a95e982b4492abe43ba46945",
        335_374,
    ),
    (
        "org.json:json:20230311",
        "https://mcphackers.org/libraries",
        "d2c95f0a83b1b2b28131d46abfe8e68f7dc07ede",
        65_667,
    ),
    (
        "org.ow2.asm:asm:9.10.1",
        "https://maven.fabricmc.net",
        "ada2141c0cc52ee8f5c48cd5fa4ce0e794f22236",
        126_151,
    ),
    (
        "org.ow2.asm:asm-tree:9.10.1",
        "https://maven.fabricmc.net",
        "e244332a17564c1d1572449399a842de35881be2",
        51_958,
    ),
    (
        "org.ow2.asm:asm-commons:9.10.1",
        "https://maven.fabricmc.net",
        "4229e4c55fd8e01c23f9fe9884075cc628aacc50",
        74_840,
    ),
];
/// The arguments for the new wrapper, each with its name.
const ARGUMENTS: &str = "--username ${auth_player_name} --uuid ${auth_uuid} \
    --session ${auth_session} --accessToken ${auth_access_token} --version ${version_name} \
    --gameDir ${game_directory} --assetsDir ${assets_root} --assetIndex ${assets_index_name}";

/// Changes `version` to open a window of LWJGL if `platform` is macOS and its window would
/// belong to Java.
pub(crate) fn replace(version: &mut VersionJson, platform: Platform) {
    if platform.os != OsName::Osx || version.main_class != MOJANGS_CLASS {
        return;
    }

    let mut libraries = Vec::new();
    for (name, repository, sha1, size) in LIBRARIES {
        let path = MavenId::parse(name)
            .expect("the names are part of Forb")
            .path();
        libraries.push(LoaderLibrary {
            name: name.into(),
            url: format!("{repository}/{path}"),
            path,
            sha1: sha1.into(),
            size: Some(size),
        });
    }
    // These versions expect skins in their own shape.
    let skins = match version.kind {
        VersionKind::OldAlpha | VersionKind::OldBeta => "pre-b1.9-pre4",
        _ => "pre-1.8",
    };
    let mut profile = LoaderProfile::new(version.version_id.clone(), MAIN_CLASS.into());
    profile.libraries = libraries;
    profile.old_arguments = Some(format!("{ARGUMENTS} --skinProxy {skins}"));

    let is_needed = |name: &str| !NOT_NEEDED.iter().any(|it| name.starts_with(it));
    version.libraries.retain(|it| is_needed(&it.name));
    profile.apply(version);
}

#[cfg(test)]
mod test_old_window {
    use super::{MAIN_CLASS, MOJANGS_CLASS, replace};
    use crate::mojang::models::{OsName, Platform, VersionJson};

    fn replaced(version_id: &str, os: OsName) -> VersionJson {
        let mut version = VersionJson::fixture(version_id);
        let arch = "aarch64";
        replace(&mut version, Platform { os, arch });
        version
    }

    #[test]
    fn replaces_javas_window_on_a_mac() {
        let beta = replaced("b1.7.3", OsName::Osx);
        assert_eq!(beta.main_class, MAIN_CLASS);
        let arguments = beta.minecraft_arguments.unwrap();
        assert!(arguments.starts_with("--username ${auth_player_name} --uuid"));
        assert!(arguments.ends_with(" --skinProxy pre-b1.9-pre4"));
        let names: Vec<_> = beta.libraries.iter().map(|it| it.name.as_str()).collect();
        assert_eq!(names[0], "org.mcphackers:launchwrapper:1.3.0");
        assert!(names.contains(&"org.lwjgl.lwjgl:lwjgl:2.9.0"));
        assert!(!names.iter().any(|it| it.starts_with("net.minecraft:")));
        assert!(!names.iter().any(|it| it.contains(":asm-all:")));
        let wrapper = beta.libraries[0].downloads.artifact.as_ref().unwrap();
        let end = "/org/mcphackers/launchwrapper/1.3.0/launchwrapper-1.3.0.jar";
        assert!(wrapper.url.ends_with(end));
    }

    #[test]
    fn leaves_everything_else_alone() {
        assert_eq!(replaced("b1.7.3", OsName::Linux).main_class, MOJANGS_CLASS);
        let newer = replaced("1.12.2", OsName::Osx);
        assert_eq!(newer.main_class, "net.minecraft.client.main.Main");
    }
}
