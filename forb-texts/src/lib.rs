//! What Forb says in every language that it speaks, for any interface.

#![forbid(unsafe_code)]

use std::time::Duration;

use forb_core::Language;

mod arabic;
mod describe;
mod english;
mod german;
mod groups;
mod short;

use arabic::ARABIC;
use english::ENGLISH;
use german::GERMAN;
pub use groups::*;
pub use short::{host_of, short_path, short_version};

/// Everything Forb says, where a missing translation doesn't compile.
pub struct Texts {
    pub common: CommonTexts,
    pub window: WindowTexts,
    pub home: HomeTexts,
    pub instance: InstanceTexts,
    pub files: FilesTexts,
    pub places: PlacesTexts,
    pub games: GamesTexts,
    pub server: ServerTexts,
    pub new_instance: NewInstanceTexts,
    pub browser: BrowserTexts,
    pub versions: VersionsTexts,
    pub screenshots: ScreenshotsTexts,
    pub skins: SkinsTexts,
    pub accounts: AccountsTexts,
    pub news: NewsTexts,
    pub settings: SettingsTexts,
    pub tasks: TasksTexts,
    pub messages: MessagesTexts,
    pub errors: ErrorsTexts,
}

impl Texts {
    /// The texts in `language`.
    pub fn of(language: Language) -> &'static Self {
        match language {
            Language::English => &ENGLISH,
            Language::Arabic => &ARABIC,
            Language::German => &GERMAN,
        }
    }
}

/// The system's language, or English if Forb doesn't speak it.
pub fn system_language() -> Language {
    let mut locales = sys_locale::get_locales();
    locales
        .find_map(|locale| language_of(&locale))
        .unwrap_or(Language::English)
}

/// The language of a locale like "de_DE.UTF-8", if Forb speaks it.
fn language_of(locale: &str) -> Option<Language> {
    Language::from_code(locale.split(['-', '_', '.']).next()?)
}

const MINUTE: u64 = 60;
const HOUR: u64 = 60 * MINUTE;
const DAY: u64 = 24 * HOUR;

/// A length of time in its biggest unit.
enum Span {
    Moment,
    Minutes(u64),
    Hours(u64),
    /// Up to two months.
    Days(u64),
    Months(u64),
    Years(u64),
}

impl Span {
    /// The biggest unit that fits into `time`.
    fn of(time: Duration) -> Self {
        match time.as_secs() {
            0..MINUTE => Self::Moment,
            seconds @ MINUTE..HOUR => Self::Minutes(seconds / MINUTE),
            seconds @ HOUR..DAY => Self::Hours(seconds / HOUR),
            seconds => match seconds / DAY {
                days @ 0..60 => Self::Days(days),
                days @ 60..365 => Self::Months(days / 30),
                days => Self::Years(days / 365),
            },
        }
    }
}

/// What speakers of `language` call it.
pub fn name_of(language: Language) -> &'static str {
    match language {
        Language::English => "English",
        Language::Arabic => "العربية",
        Language::German => "Deutsch",
    }
}

#[cfg(test)]
mod test_texts {
    use std::time::Duration;

    use forb_core::Language;

    use super::{ARABIC, ENGLISH, GERMAN, language_of};

    #[test]
    fn finds_the_language_of_a_locale() {
        assert_eq!(language_of("ar-SA"), Some(Language::Arabic));
        assert_eq!(language_of("de_DE.UTF-8"), Some(Language::German));
        assert_eq!(language_of("en"), Some(Language::English));
        assert_eq!(language_of("fr-FR"), None);
        assert_eq!(language_of(""), None);
    }

    #[test]
    fn says_when_something_was() {
        const DAY: u64 = 24 * 60 * 60;
        for (seconds, english, german, arabic) in [
            (5, "just now", "gerade eben", "الآن"),
            (60, "1 min ago", "vor 1 Min.", "قبل دقيقة"),
            (7300, "2 h ago", "vor 2 Std.", "قبل ساعتين"),
            (DAY, "yesterday", "gestern", "قبل يوم"),
            (5 * DAY, "5 days ago", "vor 5 Tagen", "قبل 5 أيام"),
            (40 * DAY, "40 days ago", "vor 40 Tagen", "قبل 40 يومًا"),
            (70 * DAY, "2 months ago", "vor 2 Monaten", "قبل شهرين"),
            (364 * DAY, "12 months ago", "vor 12 Monaten", "قبل 12 شهرًا"),
            (528 * DAY, "1 year ago", "vor 1 Jahr", "قبل سنة"),
            (800 * DAY, "2 years ago", "vor 2 Jahren", "قبل سنتين"),
        ] {
            let time = Duration::from_secs(seconds);
            assert_eq!((ENGLISH.common.ago)(time), english);
            assert_eq!((GERMAN.common.ago)(time), german);
            let found = (ARABIC.common.ago)(time).replace(['\u{200f}', '\u{202b}', '\u{202c}'], "");
            assert_eq!(found, arabic);
        }
    }
}
