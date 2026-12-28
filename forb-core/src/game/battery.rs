//! Lighter graphics for games on a battery, with the player's own values back afterwards.

use std::fs;

use serde::{Deserialize, Serialize};

use super::GameFolder;
use crate::{
    ForbResult,
    if_there::IfThere,
    options::{IRIS, OPTIONS, changed, separator},
    write::replace,
};

const SAVED_VERSION: u32 = 1;
/// The most that a game on a battery gets.
const LIMITS: [(&str, u32); 3] = [
    ("maxFps", 60),
    ("renderDistance", 8),
    ("simulationDistance", 6),
];

/// `battery.json`: what to put back.
#[derive(Debug, Serialize, Deserialize)]
struct Saved {
    version: u32,
    values: Vec<Value>,
}

/// A line of a file in the `minecraft` folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Value {
    file: String,
    name: String,
    old: String,
    lighter: String,
}

/// The value that needs less power, if this one needs more.
fn lighter(file: &str, name: &str, value: &str) -> Option<String> {
    if file == IRIS {
        return (name == "enableShaders" && value == "true").then(|| "false".into());
    }
    let (_, most) = LIMITS.iter().find(|(limited, _)| *limited == name)?;
    let is_more = value.parse::<u32>().is_ok_and(|it| it > *most);
    is_more.then(|| most.to_string())
}

/// Changes the graphics to ones that need less power, blocking.
pub(super) fn lighten(folder: &GameFolder) -> ForbResult<()> {
    let minecraft = folder.minecraft();
    let mut values = Vec::new();
    let mut files = Vec::new();
    for file in [OPTIONS, IRIS] {
        let Some(text) = fs::read_to_string(minecraft.join(file)).if_there()? else {
            continue;
        };
        for line in text.lines() {
            let Some((name, value)) = line.split_once(separator(file)) else {
                continue;
            };
            let (name, value) = (name.trim(), value.trim());
            if let Some(lighter) = lighter(file, name, value) {
                values.push(Value {
                    file: file.into(),
                    name: name.into(),
                    old: value.into(),
                    lighter,
                });
            }
        }
        let new = changed(file, &text, |name, value| lighter(file, name, value));
        files.push((minecraft.join(file), new));
    }
    if values.is_empty() {
        return Ok(());
    }

    let saved = Saved {
        version: SAVED_VERSION,
        values,
    };
    fs::write(folder.battery(), serde_json::to_vec_pretty(&saved)?)?;
    for (path, text) in files {
        replace(&path, text.as_bytes())?;
    }
    Ok(())
}

/// Puts back what `lighten` changed, unless the player changed it since then, blocking.
pub(super) fn restore(folder: &GameFolder) -> ForbResult<()> {
    let Some(saved) = fs::read_to_string(folder.battery()).if_there()? else {
        return Ok(());
    };
    let saved: Saved = serde_json::from_str(&saved)?;
    let minecraft = folder.minecraft();
    for file in [OPTIONS, IRIS] {
        let Some(text) = fs::read_to_string(minecraft.join(file)).if_there()? else {
            continue;
        };
        let new = changed(file, &text, |name, value| {
            let saved = saved
                .values
                .iter()
                .find(|it| it.file == file && it.name == name)?;
            (saved.lighter == value).then(|| saved.old.clone())
        });
        if new != text {
            replace(&minecraft.join(file), new.as_bytes())?;
        }
    }
    Ok(fs::remove_file(folder.battery())?)
}

#[cfg(test)]
mod test_battery {
    use std::fs;

    use super::{lighten, restore};
    use crate::game::GameFolder;

    #[test]
    fn puts_back_what_the_player_did_not_change() {
        let root = tempfile::tempdir().unwrap();
        let folder = GameFolder::new(root.path().join("instance"));
        fs::create_dir_all(folder.minecraft().join("config")).unwrap();
        let options = folder.minecraft().join("options.txt");
        let iris = folder.minecraft().join("config/iris.properties");
        let read = |path| fs::read_to_string(path).unwrap();

        // Nothing to do yet.
        lighten(&folder).unwrap();
        restore(&folder).unwrap();

        let before = "version:4900\nmaxFps:260\nrenderDistance:16\nsimulationDistance:5\nkey_a:b\n";
        fs::write(&options, before).unwrap();
        fs::write(&iris, "#Mon\nenableShaders=true\nshaderPack=x.zip\n").unwrap();
        lighten(&folder).unwrap();
        let light = "version:4900\nmaxFps:60\nrenderDistance:8\nsimulationDistance:5\nkey_a:b\n";
        assert_eq!(read(&options), light);
        assert_eq!(read(&iris), "#Mon\nenableShaders=false\nshaderPack=x.zip\n");

        fs::write(
            &options,
            light.replace("renderDistance:8", "renderDistance:10"),
        )
        .unwrap();
        restore(&folder).unwrap();
        assert_eq!(read(&options), before.replace(":16", ":10"));
        assert_eq!(read(&iris), "#Mon\nenableShaders=true\nshaderPack=x.zip\n");
        assert!(!folder.battery().exists());
    }
}
