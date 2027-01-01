//! Shorter forms of versions, folders, addresses and sizes.

use std::{env, path::Path};

use forb_core::{Loader, LoaderKind};

use crate::Texts;

/// "0.9.6" for "mc26.1.2-0.9.6-fabric", without the version of Minecraft and the mod loader
/// unless there's nothing else.
pub fn short_version(version: &str, version_id: &str, loader: LoaderKind) -> String {
    let loader = loader.to_string();
    let is_common = |part: &str| {
        let game = part.strip_prefix("mc").unwrap_or(part);
        let rest = version_id.strip_prefix(game);
        let is_game =
            game.contains('.') && rest.is_some_and(|it| it.is_empty() || it.starts_with('.'));
        is_game || part.eq_ignore_ascii_case(&loader)
    };

    let mut short = String::new();
    for part in version.split_inclusive(['-', '+', '_', ' ']) {
        let name = part.trim_end_matches(['-', '+', '_', ' ']);
        if !is_common(name) {
            short.push_str(part);
        }
    }
    let short = short.trim_end_matches(['-', '+', '_', ' ']);
    let is_version = short.contains(|it: char| it.is_ascii_digit());
    if is_version { short } else { version }.to_owned()
}

/// "~/Music" for a folder in the player's own one.
pub fn short_path(path: &Path) -> String {
    let home = env::home_dir();
    match home.and_then(|home| Some(path.strip_prefix(home).ok()?.to_path_buf())) {
        Some(inside) if inside.as_os_str().is_empty() => "~".into(),
        Some(inside) => format!("~/{}", inside.display()),
        None => path.display().to_string(),
    }
}

/// "ko-fi.com" for an address there.
pub fn host_of(address: &str) -> String {
    let rest = address.split_once("://").map_or(address, |it| it.1);
    let host = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    host.trim_start_matches("www.").to_owned()
}

/// Names, numbers and sizes, written like the language does.
impl Texts {
    /// "Minecraft 1.21.1".
    pub fn game_version(&self, version_id: &str) -> String {
        format!("{} {version_id}", self.new_instance.minecraft)
    }

    /// "NeoForge 21.1.268 · Minecraft 1.21.1".
    pub fn version_line(&self, version_id: &str, loader: Option<&Loader>) -> String {
        let game = self.game_version(version_id);
        match loader {
            Some(loader) => format!("{loader} · {game}"),
            None => game,
        }
    }

    /// "1.2" for one place.
    pub fn number(&self, number: f64, places: usize) -> String {
        let text = format!("{number:.places$}");
        text.replace('.', &self.common.decimal.to_string())
    }

    /// "950", "1.2K" or "269M".
    pub fn short_number(&self, number: u64) -> String {
        let (number, unit) = match number {
            0..1000 => return number.to_string(),
            1000..1_000_000 => (number as f64 / 1000., "K"),
            _ => (number as f64 / 1_000_000., "M"),
        };
        let places = usize::from(number < 10.);
        format!("{}{unit}", self.number(number, places))
    }

    /// "72.0 MB".
    pub fn megabytes(&self, bytes: u64) -> String {
        format!("{} MB", self.number(bytes as f64 / 1_000_000., 1))
    }

    /// "6 GB", or "6.5 GB".
    pub fn gigabytes(&self, megabytes: u32) -> String {
        let tenths = (f64::from(megabytes) / 1024. * 10.).round();
        let places = usize::from(tenths % 10. != 0.);
        format!("{} GB", self.number(tenths / 10., places))
    }

    /// "512 GB", or "1.2 TB".
    pub fn disk_size(&self, bytes: u64) -> String {
        let gigabytes = bytes as f64 / 1_000_000_000.;
        if gigabytes < 10. {
            format!("{} GB", self.number(gigabytes, 1))
        } else if gigabytes < 1000. {
            format!("{} GB", self.number(gigabytes, 0))
        } else {
            format!("{} TB", self.number(gigabytes / 1000., 1))
        }
    }

    /// "12 KB", "72.0 MB" or "3.4 GB".
    pub fn file_size(&self, bytes: u64) -> String {
        if bytes < 1_000_000 {
            format!("{} KB", bytes.div_ceil(1000))
        } else if bytes < 1_000_000_000 {
            self.megabytes(bytes)
        } else {
            self.disk_size(bytes)
        }
    }

    /// "38%" for 0.38.
    pub fn share(&self, share: f64) -> String {
        (self.common.percent)((share * 100.).round() as u32)
    }
}

#[cfg(test)]
mod test_short {
    use forb_core::LoaderKind;

    use super::{host_of, short_version};
    use crate::{ENGLISH, GERMAN};

    #[test]
    fn shortens_versions() {
        for (version, short) in [
            ("mc26.1.2-0.9.6-fabric", "0.9.6"),
            ("0.155.5+26.1.2", "0.155.5"),
            ("1.11.2+26.1-Fabric", "1.11.2"),
            ("v2.3-beta.1", "v2.3-beta.1"),
            // Neither of these is the version of Minecraft.
            ("26.1.20", "26.1.20"),
            ("26-fabric", "26"),
            // Nothing else is left.
            ("26.1.2-fabric", "26.1.2-fabric"),
            ("", ""),
        ] {
            let result = short_version(version, "26.1.2", LoaderKind::Fabric);
            assert_eq!(result, short, "{version}");
        }
    }

    #[test]
    fn sizes() {
        assert_eq!(ENGLISH.short_number(999), "999");
        assert_eq!(ENGLISH.short_number(1234), "1.2K");
        assert_eq!(ENGLISH.short_number(45_600), "46K");
        assert_eq!(ENGLISH.short_number(269_332_536), "269M");
        assert_eq!(ENGLISH.megabytes(72_040_000), "72.0 MB");
        assert_eq!(ENGLISH.megabytes(0), "0.0 MB");
        assert_eq!(ENGLISH.disk_size(3_140_000_000), "3.1 GB");
        assert_eq!(ENGLISH.disk_size(512_300_000_000), "512 GB");
        assert_eq!(ENGLISH.disk_size(1_230_000_000_000), "1.2 TB");
        assert_eq!(ENGLISH.file_size(0), "0 KB");
        assert_eq!(ENGLISH.file_size(1200), "2 KB");
        assert_eq!(GERMAN.file_size(72_040_000), "72,0 MB");
        assert_eq!(GERMAN.gigabytes(6656), "6,5 GB");
        assert_eq!(GERMAN.share(0.38), "38 %");
    }

    #[test]
    fn shows_memory() {
        assert_eq!(ENGLISH.gigabytes(6144), "6 GB");
        assert_eq!(ENGLISH.gigabytes(6656), "6.5 GB");
        assert_eq!(ENGLISH.gigabytes(10240), "10 GB");
    }

    #[test]
    fn names_websites() {
        assert_eq!(host_of("https://www.patreon.com/jelly?x"), "patreon.com");
        assert_eq!(host_of("https://ko-fi.com"), "ko-fi.com");
    }
}
