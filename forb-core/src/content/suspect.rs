//! Which mod an ID, a file or a stack trace belongs to.

use std::{
    borrow::Cow,
    collections::HashSet,
    fs::File,
    io::{BufReader, Cursor, Read, Seek},
    path::Path,
};

use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use zip::ZipArchive;

use super::{ModInfo, jars, shown_name};
use crate::{ForbResult, archive::read_zip};

/// A mod in an instance.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NamedMod {
    /// Like `Mod::file`.
    pub file: String,
    pub name: String,
}

impl NamedMod {
    /// The mod's path in the `minecraft` folder while it's switched on.
    pub fn path(&self) -> String {
        format!("mods/{}", self.file)
    }
}

/// Mods that can have caused something, with what's in their files.
pub(crate) struct Suspects(Vec<Suspect>);

/// A mod that can have caused something.
struct Suspect {
    known_as: NamedMod,
    info: ModInfo,
    /// What's in its file, which isn't kept open.
    files: HashSet<String>,
}

impl Suspects {
    /// Opens every mod in the folder `mods` that's switched on, skipping broken ones, blocking.
    pub(crate) fn read(mods: &Path) -> ForbResult<Self> {
        let jars = jars(mods)?.into_par_iter().filter(|it| it.on);
        let suspects = jars.filter_map(|jar| {
            let archive = read_zip(File::open(&jar.path).ok()?).ok()?;
            let info = ModInfo::read(&jar.path);
            let name = shown_name(&jar, &info);
            Some(Suspect {
                known_as: NamedMod {
                    file: jar.file,
                    name,
                },
                info,
                files: archive
                    .file_names()
                    .flatten()
                    // Classes inside of others aren't needed.
                    .filter(|it| !it.contains('$'))
                    .map(Into::into)
                    .collect(),
            })
        });
        Ok(Self(suspects.collect()))
    }

    /// The first mod that `is_it` is true for.
    fn find(&self, is_it: impl FnMut(&&Suspect) -> bool) -> Option<NamedMod> {
        self.0.iter().find(is_it).map(|it| it.known_as.clone())
    }

    /// The mod with this ID, or the one that has it inside.
    pub(crate) fn with_id(&self, id: &str) -> Option<NamedMod> {
        // Mixin can't write every ID as it is.
        let plain = |id: &str| id.replace('-', "_");
        let wanted = plain(id);
        let is_it = |it: &&Suspect| it.info.id.as_ref().is_some_and(|id| plain(id) == wanted);
        let has_it = |it: &&Suspect| it.info.provides.iter().any(|id| plain(id) == wanted);
        self.find(is_it).or_else(|| self.find(has_it))
    }

    /// The mod that has this file inside.
    pub(crate) fn with_file(&self, path: &str) -> Option<NamedMod> {
        self.find(|it| it.files.contains(path))
    }

    /// The first mod in the stack trace of `error`.
    pub(crate) fn in_trace(&self, error: &str) -> Option<NamedMod> {
        let lines = error.lines().map(str::trim_start);
        let mut calls = lines.filter_map(|it| it.strip_prefix("at "));
        calls.find_map(|call| {
            let class = class_file(call);
            self.find(|suspect| {
                let has_class = class
                    .as_ref()
                    .is_some_and(|class| suspect.files.contains(class));
                has_class
                    || suspect
                        .info
                        .id
                        .as_ref()
                        .is_some_and(|id| mentions(call, id))
            })
        })
    }
}

/// The first mod in the folder `mods` that's switched on and has a class that names all of
/// `names`, blocking.
pub(crate) fn mod_naming(mods: &Path, names: &[String]) -> ForbResult<Option<NamedMod>> {
    let jars = jars(mods)?.into_par_iter().filter(|it| it.on);
    let found = jars.find_map_first(|jar| {
        let file = match File::open(&jar.path) {
            Ok(file) => file,
            Err(error) => return Some(Err(error.into())),
        };
        has_class_naming(BufReader::new(file), names).then(|| {
            let name = shown_name(&jar, &ModInfo::read(&jar.path));
            Ok(NamedMod {
                file: jar.file,
                name,
            })
        })
    });
    found.transpose()
}

/// Whether a jar or one inside of it has a class that names all of `names`, skipping broken
/// ones, blocking.
fn has_class_naming(jar: impl Read + Seek, names: &[String]) -> bool {
    let Ok(mut archive) = ZipArchive::new(jar) else {
        return false;
    };
    (0..archive.len()).any(|index| {
        let Ok(mut file) = archive.by_index(index) else {
            return false;
        };
        let name = file.name().map(Cow::into_owned).unwrap_or_default();
        let mut bytes = Vec::new();
        if name.ends_with(".class") {
            file.read_to_end(&mut bytes).is_ok()
                && class_texts(&bytes)
                    .is_some_and(|it| names.iter().all(|name| it.contains(name.as_bytes())))
        } else if name.ends_with(".jar") {
            file.read_to_end(&mut bytes).is_ok() && has_class_naming(Cursor::new(bytes), names)
        } else {
            false
        }
    })
}

/// Every text in a class file, which includes what it calls, or `None` for something else:
/// <https://docs.oracle.com/javase/specs/jvms/se25/html/jvms-4.html#jvms-4.4>.
fn class_texts(class: &[u8]) -> Option<HashSet<&[u8]>> {
    let number = |at: usize| Some(u16::from_be_bytes([*class.get(at)?, *class.get(at + 1)?]));
    let count = number(8)?;
    let mut texts = HashSet::new();
    let (mut entry, mut at) = (1, 10);
    while entry < count {
        let size = match class.get(at)? {
            1 => {
                let length = usize::from(number(at + 1)?);
                texts.insert(class.get(at + 3..at + 3 + length)?);
                2 + length
            }
            // Longs and doubles count twice.
            5 | 6 => {
                entry += 1;
                8
            }
            3 | 4 | 9..=12 | 17 | 18 => 4,
            15 => 3,
            7 | 8 | 16 | 19 | 20 => 2,
            _ => return None,
        };
        at += 1 + size;
        entry += 1;
    }
    Some(texts)
}

/// The file of the class in a line of a stack trace, e.g., "net/example/Mod.class" for
/// "knot//net.example.Mod$1.run(Mod.java:7)".
fn class_file(call: &str) -> Option<String> {
    let (method, _) = call.split_once('(')?;
    let method = method.rsplit('/').next()?;
    let (class, _) = method.rsplit_once('.')?;
    let outer = class.split('$').next()?;
    Some(format!("{}.class", outer.replace('.', "/")))
}

/// Whether `call` names the mod `id`, e.g., "TRANSFORMER/id@1.0/" from NeoForge or
/// "handler$abc000$id$name" from Mixin.
fn mentions(call: &str, id: &str) -> bool {
    call.contains(&format!("/{id}@")) || call.contains(&format!("${id}$"))
}

#[cfg(test)]
mod test_suspect {
    use std::{fs::File, io::Write, path::Path};

    use zip::{ZipWriter, write::SimpleFileOptions};

    use super::{Suspects, class_file};

    fn jar(path: &Path, id: &str, class: &str) {
        let mut jar = ZipWriter::new(File::create(path).unwrap());
        let options = SimpleFileOptions::default();
        jar.start_file("fabric.mod.json", options).unwrap();
        write!(jar, r#"{{"id": "{id}", "name": "The {id}"}}"#).unwrap();
        jar.start_file(class, options).unwrap();
        jar.finish().unwrap();
    }

    #[test]
    fn finds_the_first_mod() {
        let mods = tempfile::tempdir().unwrap();
        jar(
            &mods.path().join("a.jar"),
            "snoop",
            "net/snoop/Reader.class",
        );
        jar(&mods.path().join("b.jar"), "maps", "org/maps/Maps.class");
        std::fs::write(mods.path().join("broken.jar"), "no zip").unwrap();
        jar(&mods.path().join("off.jar.disabled"), "off", "Off.class");
        let suspect = |calls: &[&str]| {
            let calls = calls.iter().map(|it| format!("\n\tat {it}"));
            let error = format!("java.io.IOException: no{}", calls.collect::<String>());
            let suspects = Suspects::read(mods.path()).unwrap();
            suspects.in_trace(&error).map(|it| it.name)
        };

        assert_eq!(
            suspect(&[
                "java.base/java.io.FileInputStream.open0(Native Method)",
                "knot//net.minecraft.client.Main.main(Main.java:1)",
                "knot//net.snoop.Reader$Inner.lambda$read$0(Reader.java:12)",
                "knot//org.maps.Maps.save(Maps.java:3)",
            ]),
            Some("The snoop".into())
        );
        assert_eq!(
            suspect(&["TRANSFORMER/maps@1.2/deep.inside.Library.call(Library.java:1)"]),
            Some("The maps".into())
        );
        assert_eq!(
            suspect(&["net.minecraft.client.Main.handler$zza000$maps$start(Main.java:1)"]),
            Some("The maps".into())
        );
        assert_eq!(
            suspect(&["net.minecraft.client.Main.main(Main.java:1)"]),
            None
        );
        assert_eq!(suspect(&["knot//Off.run(Off.java:1)"]), None);
        assert_eq!(suspect(&[]), None);

        let suspects = Suspects::read(mods.path()).unwrap();
        let file = |found: Option<super::NamedMod>| found.map(|it| it.file);
        assert_eq!(file(suspects.with_id("maps")), Some("b.jar".into()));
        assert_eq!(
            file(suspects.with_file("net/snoop/Reader.class")),
            Some("a.jar".into())
        );
        assert_eq!(file(suspects.with_id("off")), None);
    }

    #[test]
    fn reads_classes() {
        let class = |call: &str| class_file(call).unwrap_or_default();
        assert_eq!(class("a.b.C.d(C.java:1)"), "a/b/C.class");
        assert_eq!(class("java.base/a.b.C$D.<init>(C.java)"), "a/b/C.class");
        assert_eq!(class("nonsense"), "");
    }
}
