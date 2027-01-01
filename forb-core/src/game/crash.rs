//! Why a game crashed, from what it wrote.

use std::path::Path;

use super::{GameLogEntry, GameLogLevel};
use crate::{
    ForbResult,
    content::{NamedMod, Suspects, mod_naming},
};

/// How many entries at the end of the log can say why the game crashed.
const LAST_ENTRIES: usize = 3000;
/// How many of the last entries can have the error that ended the game.
const LAST_ERRORS: usize = 30;
const NO_MEMORY: [&str; 2] = [
    "java.lang.OutOfMemoryError: Java heap space",
    "java.lang.OutOfMemoryError: GC overhead limit exceeded",
];
/// How Java starts an error that ends a program.
const IN_MAIN: &str = "Exception in thread \"main\"";
/// How many letters of the game's own message the player gets to see.
const LONGEST_MESSAGE: usize = 200;
const REPORT: &str = "---- Minecraft Crash Report ----";
/// Where the part of a crash report ends that names the error.
const REPORT_DETAILS: &str = "A detailed walkthrough of the error";

/// Why a game crashed, as far as Forb can tell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CrashReason {
    /// The game used up the memory that it may have.
    OutOfMemory,
    /// A library outside of Java failed, e.g., "libopenal.dylib".
    Library(String),
    /// The mod is made for a newer Java.
    OldJava(NamedMod),
    /// Something that the mod needs isn't there, or is the wrong version.
    Needs {
        by: NamedMod,
        what: String,
        is_there: bool,
    },
    /// The mod doesn't work together with another one.
    Clash(NamedMod, NamedMod),
    /// The mod uses a part of Minecraft that this version doesn't have.
    OtherMinecraft(NamedMod),
    /// Most likely this mod's code, but maybe another one's fault.
    Mod(NamedMod),
    /// Forb doesn't know more than the last thing that the game called fatal.
    Said(String),
}

impl CrashReason {
    /// The mods to switch off before the game starts again.
    pub fn suspects(&self) -> Vec<&NamedMod> {
        match self {
            Self::Clash(first, second) => vec![first, second],
            Self::OldJava(found) | Self::OtherMinecraft(found) | Self::Mod(found) => vec![found],
            Self::Needs { by, .. } => vec![by],
            Self::OutOfMemory | Self::Library(_) | Self::Said(_) => Vec::new(),
        }
    }

    /// Whether the game or its mod loader telling_line so, unlike a good guess.
    pub fn is_certain(&self) -> bool {
        !matches!(self, Self::Mod(_) | Self::Library(_))
    }

    /// Whether getting another mod can help.
    pub fn misses_mod(&self) -> bool {
        matches!(
            self,
            Self::Needs {
                is_there: false,
                ..
            }
        )
    }

    /// Whether the instance's settings can help.
    pub fn is_about_settings(&self) -> bool {
        matches!(self, Self::OutOfMemory | Self::OldJava(_))
    }
}

/// Looks for the reason in the end of a game's log, with the mods from the folder `mods`,
/// blocking.
pub(super) fn reason(log: &[GameLogEntry], mods: &Path) -> ForbResult<Option<CrashReason>> {
    let log = &log[log.len().saturating_sub(LAST_ENTRIES)..];
    let lines: Vec<_> = log.iter().flat_map(|it| it.text.lines()).collect();
    if let Some(library) = library(&lines) {
        return Ok(Some(CrashReason::Library(library)));
    }

    let suspects = Suspects::read(mods)?;
    if let Some(found) = needs(&lines, &suspects) {
        return Ok(Some(found));
    }
    if lines
        .iter()
        .any(|line| NO_MEMORY.iter().any(|it| line.contains(it)))
    {
        return Ok(Some(CrashReason::OutOfMemory));
    }
    if let Some(found) = old_java(&lines, &suspects) {
        return Ok(Some(CrashReason::OldJava(found)));
    }

    let error = last_error(log);
    if let Some(names) = error.as_deref().and_then(missing_part)
        && let Some(found) = mod_naming(mods, &names)?
    {
        return Ok(Some(CrashReason::OtherMinecraft(found)));
    }
    let found = failed_to_start(&lines, &suspects)
        .or_else(|| failed_mixin(&lines, &suspects))
        .or_else(|| {
            // What caused the others is at the end.
            let mut causes = error.as_deref()?.rsplit("\nCaused by: ");
            causes.find_map(|it| suspects.in_trace(it))
        });
    let last_words = || {
        let is_fatal = |it: &&GameLogEntry| {
            let source = it.source.as_ref();
            source.is_some_and(|it| it.level == GameLogLevel::Fatal)
        };
        let line = telling_line(&log.iter().rfind(is_fatal)?.text)?;
        let line: String = line.chars().take(LONGEST_MESSAGE).collect();
        (!line.is_empty()).then_some(CrashReason::Said(line))
    };
    Ok(found.map(CrashReason::Mod).or_else(last_words))
}

/// The most telling line of a fatal message: the error at the bottom of its stack trace,
/// without the package that it's from, or its first line.
fn telling_line(text: &str) -> Option<&str> {
    let mut causes = text.lines().filter_map(|it| it.strip_prefix("Caused by: "));
    let error = causes.next_back().or_else(|| {
        let lines = text.lines().zip(text.lines().skip(1));
        let mut starts = lines.filter(|(_, next)| next.starts_with("\tat "));
        starts.next().map(|(line, _)| line)
    });
    let Some(error) = error else {
        return text.lines().next().map(str::trim);
    };
    let name = error.split(':').next()?;
    // It can also be a sentence with a point.
    let is_class = !name.contains(char::is_whitespace);
    let package = name.rfind('.').filter(|_| is_class);
    Some(error[package.map_or(0, |it| it + 1)..].trim())
}

/// The library in "# C  [libopenal.dylib+0x4c2f0]  alcOpenDevice+0x10", which Java writes
/// when something outside of it fails.
fn library(lines: &[&str]) -> Option<String> {
    let title_index = lines.iter().position(|it| *it == "# Problematic frame:")?;
    let frame = lines.get(title_index + 1)?.strip_prefix("# C")?;
    let (name, _) = frame.trim_start().strip_prefix('[')?.split_once('+')?;
    Some(name.to_owned())
}

/// A mod in a message of a mod loader: "'Fabric API' (fabric-api) 1.0" or "fabric-api 1.0",
/// returning its ID and its name.
fn mod_in(text: &str) -> Option<(&str, &str)> {
    let text = text.trim();
    let text = text.strip_prefix("mod ").unwrap_or(text);
    match text.strip_prefix('\'') {
        Some(quoted) => {
            let (name, rest) = quoted.split_once("' (")?;
            Some((rest.split_once(')')?.0, name))
        }
        None => {
            let id = text.split_whitespace().next()?;
            Some((id, id))
        }
    }
}

/// What a mod loader says about mods that don't fit together.
fn needs(lines: &[&str], suspects: &Suspects) -> Option<CrashReason> {
    lines.iter().find_map(|line| {
        let line = line.trim();
        fabric_need(line, suspects).or_else(|| forge_need(line, suspects))
    })
}

/// Reads "- Mod 'A' (a) 1.0 requires version 2 or later of mod 'B' (b), which is missing!".
fn fabric_need(line: &str, suspects: &Suspects) -> Option<CrashReason> {
    let line = line.strip_prefix("- Mod ")?.strip_suffix('!')?;
    let by = suspects.with_id(mod_in(line)?.0)?;
    for verb in [" is incompatible with ", " conflicts with "] {
        if let Some((_, other)) = line.split_once(verb) {
            let (other, _) = other.split_once(',')?;
            let (_, other) = other.rsplit_once(" of ")?;
            let other = suspects.with_id(mod_in(other)?.0)?;
            return (other != by).then_some(CrashReason::Clash(by, other));
        }
    }

    let (_, what) = line.split_once(" requires ")?;
    let (what, is_there) = match what.split_once(", which is missing") {
        Some((what, _)) => (what, false),
        None => (what.split_once(", but only the wrong version")?.0, true),
    };
    let (id, name) = mod_in(what.rsplit_once(" of ")?.1)?;
    if id == "java" {
        return Some(CrashReason::OldJava(by));
    }
    Some(CrashReason::Needs {
        by,
        what: name.to_owned(),
        is_there,
    })
}

/// Reads "Mod ID: 'b', Requested by: 'a', Expected range: '[2,)', Actual version:
/// '[MISSING]'".
fn forge_need(line: &str, suspects: &Suspects) -> Option<CrashReason> {
    let mut parts = line.strip_prefix("Mod ID: '")?.split('\'').step_by(2);
    let what = parts.next()?.to_owned();
    let (by, _range, version) = (parts.next()?, parts.next()?, parts.next()?);
    Some(CrashReason::Needs {
        by: suspects.with_id(by)?,
        what,
        is_there: version != "[MISSING]",
    })
}

/// The mod in "UnsupportedClassVersionError: org/a/Main has been compiled by a more recent
/// version of the Java Runtime".
fn old_java(lines: &[&str], suspects: &Suspects) -> Option<NamedMod> {
    let mut classes = lines
        .iter()
        .filter_map(|line| {
            let (_, class) = line.split_once("UnsupportedClassVersionError: ")?;
            class.split_whitespace().next()
        })
        .map(|it| format!("{it}.class"));
    classes.find_map(|it| suspects.with_file(&it))
}

/// The mod whose start failed, in the words of its mod loader.
fn failed_to_start(lines: &[&str], suspects: &Suspects) -> Option<NamedMod> {
    // Fabric writes "Could not execute entrypoint stage 'main' due to errors, provided by
    // 'a'", where the last one caused the others.
    let failed = lines.iter().filter(|it| it.contains("entrypoint"));
    let mut ids = failed.filter_map(|it| it.split_once(" provided by '")?.1.split('\'').next());
    if let Some(found) = ids.next_back().and_then(|id| suspects.with_id(id)) {
        return Some(found);
    }

    // NeoForge and Forge: "Name (id) has failed to load correctly".
    lines.iter().find_map(|line| {
        let name = [
            " has failed to load correctly",
            " encountered an error during",
        ]
        .iter()
        .find_map(|it| line.split_once(it))?
        .0;
        suspects.with_id(name.strip_suffix(')')?.rsplit_once('(')?.1)
    })
}

/// The mod whose change to another class failed: "Caused by: ...MixinApplyError: Mixin
/// [a.mixins.json:B from mod a] from phase [DEFAULT]".
fn failed_mixin(lines: &[&str], suspects: &Suspects) -> Option<NamedMod> {
    let mut causes = lines
        .iter()
        .rev()
        .filter(|it| it.starts_with("Caused by: "))
        .filter_map(|line| {
            let (before, after) = line.split_once(".json:")?;
            let config = before.rsplit([' ', '[']).next()?;
            Some((format!("{config}.json"), after))
        });
    causes.find_map(|(config, after)| {
        let id = after
            .split_once(" from mod ")
            .and_then(|(_, it)| it.split([' ', ']']).next());
        let named = id.and_then(|it| suspects.with_id(it));
        named.or_else(|| suspects.with_file(&config))
    })
}

/// The part of Minecraft that `error` says is missing, as Java names it in a class file:
/// the class, then the method or field and its types.
fn missing_part(error: &str) -> Option<Vec<String>> {
    let lines = error.lines().map(|it| it.trim_start_matches("Caused by: "));
    let mut parts = lines.filter_map(|line| {
        let (kind, what) = line.strip_prefix("java.lang.")?.split_once(": ")?;
        match kind {
            // Finds 'void net.minecraft.A.run(int)'.
            "NoSuchMethodError" => {
                let (result, call) = what.trim_matches('\'').split_once(' ')?;
                let (method, arguments) = call.strip_suffix(')')?.split_once('(')?;
                let (class, name) = method.rsplit_once('.')?;
                let arguments: String = arguments
                    .split(", ")
                    .filter(|it| !it.is_empty())
                    .map(java_type)
                    .collect();
                let types = format!("({arguments}){}", java_type(result));
                Some(vec![class.replace('.', "/"), name.into(), types])
            }
            // Finds "Class net.minecraft.A does not have member field 'int count'".
            "NoSuchFieldError" => {
                let (class, field) = what
                    .strip_prefix("Class ")?
                    .split_once(" does not have member field ")?;
                let (kind, name) = field.trim_matches('\'').split_once(' ')?;
                Some(vec![class.replace('.', "/"), name.into(), java_type(kind)])
            }
            "NoClassDefFoundError" => Some(vec![what.into()]),
            _ => None,
        }
    });
    parts.find(|it| it[0].starts_with("net/minecraft/") || it[0].starts_with("com/mojang/"))
}

/// "[Lnet/minecraft/A;" for "net.minecraft.A[]".
fn java_type(name: &str) -> String {
    if let Some(inner) = name.strip_suffix("[]") {
        return format!("[{}", java_type(inner));
    }
    match name {
        "void" => "V".into(),
        "boolean" => "Z".into(),
        "byte" => "B".into(),
        "char" => "C".into(),
        "short" => "S".into(),
        "int" => "I".into(),
        "long" => "J".into(),
        "float" => "F".into(),
        "double" => "D".into(),
        class => format!("L{};", class.replace('.', "/")),
    }
}

/// The error that ended the game, with its stack trace.
fn last_error(log: &[GameLogEntry]) -> Option<String> {
    let all = || {
        let texts: Vec<_> = log.iter().map(|it| it.text.as_str()).collect();
        texts.join("\n")
    };
    if log.iter().any(|it| it.text.contains(REPORT)) {
        let all = all();
        let (_, report) = all.rsplit_once(REPORT)?;
        let error = report.split(REPORT_DETAILS).next()?;
        return Some(error.to_owned());
    }
    if log.iter().any(|it| it.text.starts_with(IN_MAIN)) {
        return all().rsplit_once(IN_MAIN).map(|(_, it)| it.to_owned());
    }

    let mut last = log.iter().rev().take(LAST_ERRORS);
    let error = last.find(|entry| {
        let is_error = entry
            .source
            .as_ref()
            .is_some_and(|it| matches!(it.level, GameLogLevel::Error | GameLogLevel::Fatal));
        is_error && entry.text.contains("\n\tat ")
    });
    error.map(|it| it.text.clone())
}

#[cfg(test)]
mod test_crash {
    use std::{fs::File, io::Write, time::SystemTime};

    use tempfile::TempDir;
    use zip::{ZipWriter, write::SimpleFileOptions};

    use super::{CrashReason, reason, telling_line};
    use crate::{GameLogEntry, GameLogLevel, GameLogSource, NamedMod};

    fn mods() -> TempDir {
        let mods = tempfile::tempdir().unwrap();
        for id in ["maps", "snoop"] {
            let path = mods.path().join(format!("{id}.jar"));
            let mut jar = ZipWriter::new(File::create(path).unwrap());
            for (name, text) in [
                ("fabric.mod.json".into(), format!(r#"{{"id": "{id}"}}"#)),
                (format!("org/{id}/Main.class"), String::new()),
                (format!("{id}.mixins.json"), String::new()),
            ] {
                jar.start_file(name, SimpleFileOptions::default()).unwrap();
                jar.write_all(text.as_bytes()).unwrap();
            }
            jar.finish().unwrap();
        }
        mods
    }

    fn entry(text: &str, level: Option<GameLogLevel>) -> GameLogEntry {
        GameLogEntry {
            number: 0,
            time: SystemTime::now(),
            source: level.map(|level| GameLogSource {
                level,
                logger: String::new(),
                thread: String::new(),
            }),
            text: text.into(),
        }
    }

    fn known(id: &str) -> NamedMod {
        NamedMod {
            file: format!("{id}.jar"),
            name: id.into(),
        }
    }

    #[test]
    fn says_the_error_instead_of_the_words_around_it() {
        let trace = "Unreported exception thrown!\njava.lang.IllegalStateException: No screen\n\tat a.B.c(B.java:1)";
        assert_eq!(
            telling_line(trace),
            Some("IllegalStateException: No screen")
        );
        let caused =
            format!("{trace}\nCaused by: java.io.IOException: Disk: gone\n\tat a.B.d(B.java:2)");
        assert_eq!(telling_line(&caused), Some("IOException: Disk: gone"));
        assert_eq!(
            telling_line("Can't open the window"),
            Some("Can't open the window")
        );
    }

    #[test]
    fn understands_loaders_and_java() {
        let mods = mods();
        let needs = |what: &str, is_there| CrashReason::Needs {
            by: known("maps"),
            what: what.into(),
            is_there,
        };
        for (text, expected) in [
            (
                "\t - Mod 'Maps' (maps) 1.0 requires version 2 or later of mod lib, which is missing!",
                needs("lib", false),
            ),
            (
                "- Mod 'Maps' (maps) 1.0 requires any 1.x version of 'Minecraft' (minecraft), but only the wrong version is present: 26.3!",
                needs("Minecraft", true),
            ),
            (
                "- Mod 'Maps' (maps) 1.0 requires version 99 of 'OpenJDK' (java), but only the wrong version is present: 25!",
                CrashReason::OldJava(known("maps")),
            ),
            (
                "- Mod 'Maps' (maps) 1.0 is incompatible with any version of mod 'Snoop' (snoop), but a matching version is present: 1.0!",
                CrashReason::Clash(known("maps"), known("snoop")),
            ),
            (
                "Missing dependencies:\n\tMod ID: 'lib', Requested by: 'maps', Expected range: '[1,)', Actual version: '[MISSING]'",
                needs("lib", false),
            ),
            (
                "java.lang.UnsupportedClassVersionError: org/snoop/Main has been compiled by a more recent version",
                CrashReason::OldJava(known("snoop")),
            ),
            (
                "java.lang.OutOfMemoryError: Java heap space",
                CrashReason::OutOfMemory,
            ),
            (
                "# Problematic frame:\n# C  [libopenal.dylib+0x4c2f0]  alcOpenDevice+0x10",
                CrashReason::Library("libopenal.dylib".into()),
            ),
            (
                "Could not execute entrypoint stage 'main' due to errors, provided by 'maps' at 'org.maps.Main'!",
                CrashReason::Mod(known("maps")),
            ),
            (
                "\t- Snoop (snoop) has failed to load correctly",
                CrashReason::Mod(known("snoop")),
            ),
            (
                "Caused by: MixinApplyError: Mixin [snoop.mixins.json:A] from phase [DEFAULT]",
                CrashReason::Mod(known("snoop")),
            ),
            (
                "Caused by: InjectionError: failed in x.mixins.json:A from mod maps failed injection check",
                CrashReason::Mod(known("maps")),
            ),
        ] {
            let found = reason(&[entry(text, None)], mods.path()).unwrap();
            assert_eq!(found, Some(expected), "{text}");
        }
    }

    #[test]
    fn finds_what_is_missing() {
        let missing = |error: &str| super::missing_part(error).unwrap_or_default().join(" ");
        assert_eq!(
            missing(
                "java.lang.NoSuchMethodError: 'net.minecraft.A net.minecraft.gui.B$C.register(java.lang.String, int[], net.minecraft.D)'\n\tat a.B"
            ),
            "net/minecraft/gui/B$C register (Ljava/lang/String;[ILnet/minecraft/D;)Lnet/minecraft/A;"
        );
        assert_eq!(
            missing(
                "a.B: x\nCaused by: java.lang.NoSuchMethodError: 'void net.minecraft.A.<init>()'"
            ),
            "net/minecraft/A <init> ()V"
        );
        assert_eq!(
            missing(
                "java.lang.NoSuchFieldError: Class net.minecraft.A does not have member field 'boolean on'"
            ),
            "net/minecraft/A on Z"
        );
        assert_eq!(
            missing("java.lang.NoClassDefFoundError: com/mojang/A"),
            "com/mojang/A"
        );
        assert_eq!(missing("java.lang.NoClassDefFoundError: org/maps/Lib"), "");
    }

    #[test]
    fn names_the_mod_for_another_minecraft() {
        /// A class file that only has texts.
        fn class(texts: &[&str]) -> Vec<u8> {
            let mut bytes = vec![0; 8];
            bytes.extend((texts.len() as u16 + 1).to_be_bytes());
            for text in texts {
                bytes.push(1);
                bytes.extend((text.len() as u16).to_be_bytes());
                bytes.extend(text.as_bytes());
            }
            bytes
        }
        fn jar(files: &[(&str, &[u8])]) -> Vec<u8> {
            let mut jar = ZipWriter::new(std::io::Cursor::new(Vec::new()));
            for (name, bytes) in files {
                jar.start_file(*name, SimpleFileOptions::default()).unwrap();
                jar.write_all(bytes).unwrap();
            }
            jar.finish().unwrap().into_inner()
        }
        let mods = mods();
        let old = class(&["net/minecraft/A", "run", "(I)V"]);
        let other = class(&["net/minecraft/A", "run", "(J)V"]);
        std::fs::write(mods.path().join("a.jar"), jar(&[("a.class", &other)])).unwrap();
        let inner = jar(&[("b.class", &old)]);
        std::fs::write(mods.path().join("b.jar"), jar(&[("in/b.jar", &inner)])).unwrap();

        let report = |method: &str| {
            let text = format!(
                "---- Minecraft Crash Report ----\njava.lang.NoSuchMethodError: '{method}'\n\tat \
                 net.minecraft.B.<clinit>(B.java:1)\n\nA detailed walkthrough of the error"
            );
            reason(&[entry(&text, None)], mods.path()).unwrap()
        };
        assert_eq!(
            report("void net.minecraft.A.run(int)"),
            Some(CrashReason::OtherMinecraft(known("b")))
        );
        assert_eq!(report("void net.minecraft.A.run()"), None);
    }

    #[test]
    fn blames_only_what_ended_the_game() {
        let mods = mods();
        let error = |id: &str| {
            let text =
                format!("Oh no\njava.lang.Error: a\n\tat knot//org.{id}.Main.a(Main.java:1)");
            entry(&text, Some(GameLogLevel::Error))
        };
        let reason = |log: &[GameLogEntry]| reason(log, mods.path()).unwrap();
        let info = || entry("fine", Some(GameLogLevel::Info));

        assert_eq!(
            reason(&[error("maps"), error("snoop")]),
            Some(CrashReason::Mod(known("snoop")))
        );
        let mut log = vec![error("maps")];
        log.extend(std::iter::repeat_with(info).take(100));
        assert_eq!(reason(&log), None);

        // The mod in the details only happened to be there.
        let report = "---- Minecraft Crash Report ----\njava.lang.Error: a\n\tat a.B.c(B.java:1)\n\
            Caused by: java.lang.Error: b\n\tat org.snoop.Main.a(Main.java:1)\n\n\
            A detailed walkthrough of the error, its code path and all known details\n\
            \tat org.maps.Main.a(Main.java:1)";
        log.push(entry(report, None));
        assert_eq!(reason(&log), Some(CrashReason::Mod(known("snoop"))));
    }
}
