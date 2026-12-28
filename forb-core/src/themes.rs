//! Themes that the player made, each one a file in the `themes` folder.

use std::{collections::BTreeMap, fs, path::PathBuf};

use kdl::{KdlDocument, KdlNode};
use tracing::info;

use crate::{
    Forb, ForbError, ForbResult, Theme,
    dir::inside,
    if_there::IfThere,
    instance::name,
    settings::{
        SettingsProblem,
        reader::{self, Found, known, name, once_each, text, texts, wrong},
    },
    write::write_safe,
};

const THEME_VERSION: i128 = 1;
/// How many colours of petals a theme has.
const PETALS: usize = 5;

/// Every colour that a theme can change, with the ones from before that count for nothing.
const COLORS: [&str; 22] = [
    "window",
    "text",
    "quiet-text",
    "accent",
    "accent-hover",
    "accent-edge",
    "on-accent",
    "menu",
    "panel",
    "card",
    "hovered",
    "current",
    "selected",
    "hairline",
    "well",
    "green",
    "off",
    "warning",
    "coral",
    "leaf",
    "horizon",
    "head-border",
];

/// The colours of a theme that the player made.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OwnTheme {
    /// The theme with every colour that this one doesn't change, e.g., "dark".
    pub based_on: Option<String>,
    /// By name, as 0xRRGGBBAA.
    pub colors: BTreeMap<String, u32>,
    /// The colours of the petals, or none.
    pub petals: Vec<u32>,
}

/// Reads "#RRGGBB" or "#RRGGBBAA".
fn color(text: &str) -> Option<u32> {
    let digits = text.strip_prefix('#')?;
    let number = u32::from_str_radix(digits, 16).ok()?;
    match digits.len() {
        6 => Some(number << 8 | 0xff),
        8 => Some(number),
        _ => None,
    }
}

fn read_color(node: &KdlNode) -> Found<u32> {
    known(node, color(&text(node)?))
}

fn read(document: &KdlDocument) -> Found<OwnTheme> {
    let mut theme = OwnTheme::default();
    for node in once_each(document)? {
        match name(node).as_str() {
            "version" => {}
            "based-on" => theme.based_on = Some(text(node)?),
            "petals" => {
                let petals: Option<Vec<_>> = texts(node)?.iter().map(|it| color(it)).collect();
                match petals {
                    Some(petals) if petals.len() == PETALS => theme.petals = petals,
                    _ => return wrong(node, SettingsProblem::WrongValue),
                }
            }
            known if COLORS.contains(&known) => {
                theme.colors.insert(known.into(), read_color(node)?);
            }
            _ => return wrong(node, SettingsProblem::Unknown),
        }
    }
    Ok(theme)
}

impl Forb {
    /// The file of one of the player's own themes.
    pub fn theme_path(&self, name: &str) -> ForbResult<PathBuf> {
        let dir = &self.inner.dir;
        inside(&dir.themes(), &format!("{name}.kdl"))
    }

    /// The names of the player's own themes.
    pub async fn own_themes(&self) -> ForbResult<Vec<String>> {
        let folder = self.inner.dir.themes();
        blocking::unblock(move || {
            let Some(entries) = fs::read_dir(folder).if_there()? else {
                return Ok(Vec::new());
            };
            let mut names: Vec<_> = entries
                .flatten()
                .filter_map(|it| {
                    let name = it.file_name().into_string().ok()?;
                    Some(name.strip_suffix(".kdl")?.to_owned())
                })
                .collect();
            names.sort();
            Ok(names)
        })
        .await
    }

    /// Reads one of the player's own themes, a small file, blocking.
    pub fn own_theme(&self, name: &str) -> ForbResult<OwnTheme> {
        let path = self.theme_path(name)?;
        reader::parse(&fs::read_to_string(&path)?, &path, THEME_VERSION, read)
    }

    /// Makes a theme that the player can change, and returns its file.
    pub async fn make_theme(&self, name: &str, text: String) -> ForbResult<PathBuf> {
        let name = name::checked(name)?;
        if Theme::is_built_in(name) {
            return Err(ForbError::NameTaken(name.into()));
        }
        let path = self.theme_path(name)?;
        if !path.exists() {
            write_safe(&self.inner.dir, &path, text.into_bytes()).await?;
            info!("made the theme '{name}'");
        }
        Ok(path)
    }
}

#[cfg(test)]
mod test_themes {
    use futures::executor::block_on;

    use super::color;
    use crate::{ForbError, testing::forb};

    #[test]
    fn makes_and_reads_themes() {
        let (_root, forb) = forb();
        assert!(block_on(forb.own_themes()).unwrap().is_empty());
        let text = "version 1\nbased-on dark\naccent \"#ff0000\"\n\
                    petals \"#000001\" \"#000002\" \"#000003\" \"#000004\" \"#000005\"\n";
        block_on(forb.make_theme("Red", text.into())).unwrap();
        // One that's there stays.
        block_on(forb.make_theme("Red", "version 1\n".into())).unwrap();
        assert_eq!(block_on(forb.own_themes()).unwrap(), ["Red"]);
        let theme = forb.own_theme("Red").unwrap();
        assert_eq!(theme.based_on.as_deref(), Some("dark"));
        assert_eq!(theme.colors["accent"], 0xff0000ff);
        assert_eq!(theme.petals.len(), 5);

        for (name, line) in [
            ("a", "accnt \"#ff0000\""),
            ("b", "accent red"),
            ("c", "petals \"#ff0000\""),
        ] {
            block_on(forb.make_theme(name, format!("version 1\n{line}\n"))).unwrap();
            assert!(forb.own_theme(name).is_err(), "{line}");
        }
        for name in ["dark", "Ocean", "clover"] {
            let made = block_on(forb.make_theme(name, String::new()));
            assert!(matches!(made, Err(ForbError::NameTaken(_))), "{name}");
        }
        let outside = forb.theme_path("../../settings");
        assert!(matches!(outside, Err(ForbError::UnsafePath(_))));
    }

    #[test]
    fn reads_colors() {
        assert_eq!(color("#0A0E1E"), Some(0x0A0E1EFF));
        assert_eq!(color("#0A0E1E80"), Some(0x0A0E1E80));
        assert_eq!(color("0A0E1E"), None);
        assert_eq!(color("#abc"), None);
    }
}
