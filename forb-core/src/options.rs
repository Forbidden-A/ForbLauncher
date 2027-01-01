//! Minecraft's own settings, and Iris's, which look almost the same.

use std::{fs, path::Path};

use crate::{ForbResult, dir::file_name, if_there::IfThere, write::replace};

/// Minecraft's settings.
pub(crate) const OPTIONS: &str = "options.txt";
/// The settings of Iris, a mod for shaders.
pub(crate) const IRIS: &str = "config/iris.properties";

/// `text` of the file `name` with other values, where `value_of` has one.
pub(crate) fn changed(
    name: &str,
    text: &str,
    value_of: impl Fn(&str, &str) -> Option<String>,
) -> String {
    let separator = separator(name);
    let change = |line: &str| {
        let (name, value) = line.split_once(separator)?;
        let new = value_of(name.trim(), value.trim())?;
        Some(format!("{name}{separator}{new}"))
    };
    let lines: Vec<_> = text
        .split('\n')
        .map(|line| change(line).unwrap_or_else(|| line.to_owned()))
        .collect();
    lines.join("\n")
}

/// What's between a name and its value in the file `name`.
pub(crate) fn separator(name: &str) -> char {
    if name == OPTIONS { ':' } else { '=' }
}

/// Lets the game use the pack `new` if it uses `old`, both as paths in the `minecraft`
/// folder, blocking.
pub(crate) fn keep_using(minecraft: &Path, old: &str, new: &str) -> ForbResult<()> {
    let (old_name, new_name) = (file_name(old), file_name(new));
    if old_name == new_name {
        return Ok(());
    }
    let file = match old.split('/').next() {
        Some("resourcepacks") => OPTIONS,
        Some("shaderpacks") => IRIS,
        _ => return Ok(()),
    };
    let Some(text) = fs::read_to_string(minecraft.join(file)).if_there()? else {
        return Ok(());
    };
    let in_list = |name: &str| serde_json::to_string(&format!("file/{name}"));
    let (old_entry, new_entry) = (in_list(old_name)?, in_list(new_name)?);
    let changed = changed(file, &text, |name, value| match name {
        "resourcePacks" | "incompatibleResourcePacks" => {
            Some(value.replace(&old_entry, &new_entry))
        }
        "shaderPack" => (value == old_name).then(|| new_name.to_owned()),
        _ => None,
    });
    if changed != text {
        replace(&minecraft.join(file), changed.as_bytes())?;
    }
    Ok(())
}

#[cfg(test)]
mod test_options {
    use std::fs;

    use super::{IRIS, OPTIONS, keep_using};

    #[test]
    fn an_updated_pack_stays_chosen() {
        let root = tempfile::tempdir().unwrap();
        let minecraft = root.path();
        let read = |name: &str| fs::read_to_string(minecraft.join(name)).unwrap();
        // Nothing to change yet.
        keep_using(minecraft, "resourcepacks/a-1.zip", "resourcepacks/a-2.zip").unwrap();

        let options = "fov:0.5\nresourcePacks:[\"vanilla\",\"file/a-1.zip\"]\nkey:file/a-1.zip\n";
        fs::write(minecraft.join(OPTIONS), options).unwrap();
        fs::create_dir(minecraft.join("config")).unwrap();
        fs::write(minecraft.join(IRIS), "#Mon\nshaderPack=b 1.zip\n").unwrap();
        keep_using(minecraft, "resourcepacks/a-1.zip", "resourcepacks/a-2.zip").unwrap();
        keep_using(minecraft, "shaderpacks/b 1.zip", "shaderpacks/b 2.zip").unwrap();
        keep_using(minecraft, "shaderpacks/other.zip", "shaderpacks/c.zip").unwrap();
        keep_using(minecraft, "mods/a.jar", "mods/b.jar").unwrap();
        let expected = "fov:0.5\nresourcePacks:[\"vanilla\",\"file/a-2.zip\"]\nkey:file/a-1.zip\n";
        assert_eq!(read(OPTIONS), expected);
        assert_eq!(read(IRIS), "#Mon\nshaderPack=b 2.zip\n");
    }
}
