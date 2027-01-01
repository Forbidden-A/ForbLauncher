//! Hiding personal details in logs that a player might share.

#[cfg(not(unix))]
use std::env;
use std::{
    borrow::Cow,
    net::{Ipv4Addr, Ipv6Addr},
    ops::Range,
    sync::Mutex,
};

use directories::BaseDirs;
#[cfg(unix)]
use rustix::system::uname;

use crate::{Forb, account::Secret, lock::lock};

const DEVICE: &str = "<device>";
const USER: &str = "<user>";
const ACCOUNT: &str = "<account>";
const ADDRESS: &str = "<address>";
/// Common user names that say nothing about the player.
const COMMON_USERS: [&str; 5] = ["admin", "home", "minecraft", "root", "user"];
/// What Minecraft writes before the name of the device that plays its sounds.
const OPENAL: &str = "OpenAL initialized on device ";
/// OpenAL adds this to the names outside of macOS.
const OPENAL_SOFT: &str = "OpenAL Soft on ";
/// What Simple Voice Chat writes before the name of a device in quotes, in small letters.
const QUOTED: [&str; 5] = [
    "audio device '",
    "microphone '",
    "microphone has changed to '",
    "speaker '",
    "speaker has changed to '",
];
/// Devices that are named after their owner, e.g., "Steve’s AirPods".
const PRODUCTS: [&str; 11] = [
    "AirPod",
    "Apple Watch",
    "Beats",
    "HomePod",
    "Mac Pro",
    "Mac Studio",
    "Mac mini",
    "MacBook",
    "iMac",
    "iPad",
    "iPhone",
];

/// Hides what a player shouldn't share with a log.
#[derive(Debug)]
pub(crate) struct Redactor {
    hidden: Vec<(String, &'static str)>,
    /// The player's name on this computer.
    user: Option<String>,
    /// The names of devices that a log mentioned.
    devices: Mutex<Vec<String>>,
}

impl Redactor {
    /// Hides `token`, the player's home folder and `accounts`, which are UUIDs without dashes.
    pub(crate) fn new(token: Option<&Secret>, accounts: &[String]) -> Self {
        let token = token.map(|token| (token.expose().to_owned(), "<token>"));
        // It usually has the player's real name in it.
        let home = BaseDirs::new().map(|dirs| dirs.home_dir().to_path_buf());
        let user = home
            .as_ref()
            .and_then(|it| it.file_name()?.to_str())
            .map(str::to_owned);
        let home = home.and_then(|it| Some((it.to_str()?.to_owned(), "~")));
        let accounts = accounts
            .iter()
            .filter(|it| it.len() == 32 && it.is_ascii())
            .flat_map(|uuid| {
                let parts = [
                    &uuid[..8],
                    &uuid[8..12],
                    &uuid[12..16],
                    &uuid[16..20],
                    &uuid[20..],
                ];
                [(uuid.clone(), ACCOUNT), (parts.join("-"), ACCOUNT)]
            });

        let hidden = token.into_iter().chain(home).chain(accounts);
        Self {
            hidden: hidden.filter(|(text, _)| text.len() > 1).collect(),
            // A shorter one would hide parts of normal texts.
            user: user.filter(|it| it.len() > 2 && !COMMON_USERS.contains(&it.as_str())),
            devices: Mutex::new(own_name().into_iter().collect()),
        }
    }

    /// Hides every known account, for logs of games that ended.
    pub(crate) fn for_accounts_of(forb: &Forb) -> Self {
        let accounts: Vec<_> = forb
            .accounts()
            .accounts
            .into_iter()
            .map(|it| it.id.to_string())
            .collect();
        Self::new(None, &accounts)
    }

    /// Replaces everything personal in `text`.
    pub(crate) fn apply(&self, text: String) -> String {
        let text = self.hidden.iter().fold(text, |text, (hidden, shown)| {
            if text.contains(hidden) {
                text.replace(hidden, shown)
            } else {
                text
            }
        });
        self.without_names(text)
    }

    /// Replaces names of devices, the player's own name and internet addresses in every line.
    fn without_names(&self, text: String) -> String {
        let mut devices = lock(&self.devices);
        for name in text.lines().filter_map(|it| Some(&it[named_device(it)?])) {
            // One word could also be something else.
            if name.contains(' ') && !devices.iter().any(|it| it == name) {
                devices.push(name.to_owned());
            }
        }

        let mut lines = Vec::new();
        for line in text.split('\n') {
            let mut line = Cow::Borrowed(line);
            if let Some(found) = named_device(&line) {
                line.to_mut().replace_range(found, DEVICE);
            }
            for name in devices.iter() {
                while let Some(found) = whole_word(&line, name) {
                    line.to_mut().replace_range(found, DEVICE);
                }
            }
            while let Some(found) = owned_device(&line) {
                line.to_mut().replace_range(found, DEVICE);
            }
            while let Some(found) = self.user.as_ref().and_then(|it| whole_word(&line, it)) {
                line.to_mut().replace_range(found, USER);
            }
            while let Some(found) = address(&line) {
                line.to_mut().replace_range(found, ADDRESS);
            }
            lines.push(line);
        }
        lines.join("\n")
    }
}

/// This computer's name in its network, e.g., "Steves-MacBook-Pro".
fn own_name() -> Option<String> {
    #[cfg(unix)]
    let name = uname().nodename().to_str().ok()?.to_owned();
    #[cfg(not(unix))]
    let name = env::var("COMPUTERNAME").ok()?;
    // Without a dash, it could be a normal word.
    name.contains('-').then_some(name)
}

/// Where the name of a device is, in a line that's about one.
fn named_device(line: &str) -> Option<Range<usize>> {
    let (start, name) = if let Some(found) = line.find(OPENAL) {
        let start = found + OPENAL.len();
        // An old log can still have its XML.
        let name = line[start..].split("]]>").next()?.trim_end();
        match name.strip_prefix(OPENAL_SOFT) {
            Some(name) => (start + OPENAL_SOFT.len(), name),
            None => (start, name),
        }
    } else {
        let small = line.to_ascii_lowercase();
        let start = QUOTED
            .iter()
            .filter_map(|it| Some(small.find(it)? + it.len()))
            .min()?;
        // The name can have an apostrophe and ends at the last one.
        (start, line[start..].rsplit_once('\'')?.0)
    };
    let has_name = !name.is_empty() && name != DEVICE;
    has_name.then(|| start..start + name.len())
}

/// Where `word` is, unless it's only a part of a longer word.
fn whole_word(line: &str, word: &str) -> Option<Range<usize>> {
    let is_inside = |it: char| it.is_alphanumeric() || it == '-' || it == '_';
    line.match_indices(word).find_map(|(start, _)| {
        let end = start + word.len();
        let is_whole = !line[..start].ends_with(is_inside) && !line[end..].starts_with(is_inside);
        is_whole.then_some(start..end)
    })
}

/// Where the internet address of a computer is, unless it's always the same one.
fn address(line: &str) -> Option<Range<usize>> {
    // Versions of mods can look like addresses.
    let small = line.to_ascii_lowercase();
    let is_about_one = ["address", "connect", "ip:"]
        .iter()
        .any(|it| small.contains(it));
    let is_in_word = |it: char| it.is_alphanumeric() || "-_+.:".contains(it);
    let runs = |is_part: fn(char) -> bool| {
        let starts = line.char_indices().filter(move |(index, it)| {
            is_part(*it) && !line[..*index].ends_with(|it| is_part(it) || is_in_word(it))
        });
        starts.map(move |(start, _)| {
            let end = line[start..].find(|it| !is_part(it));
            start..end.map_or(line.len(), |it| start + it)
        })
    };

    let v4 = runs(|it| it.is_ascii_digit() || it == '.').find_map(|run| {
        let text = line[run.clone()].trim_end_matches('.');
        let run = run.start..run.start + text.len();
        let found: Ipv4Addr = text.parse().ok()?;
        let after = &line[run.end..];
        let has_port = [":", ", "].iter().any(|separator| {
            let port = after.strip_prefix(separator);
            port.is_some_and(|it| it.starts_with(|it: char| it.is_ascii_digit()))
        });
        let is_one = is_about_one || has_port || line[..run.start].ends_with('/');
        let is_common = found.is_loopback() || found.is_unspecified() || found.is_broadcast();
        let is_longer = after.starts_with(|it: char| it.is_alphanumeric() || "-+".contains(it));
        (is_one && !is_common && !is_longer).then_some(run)
    });
    let v6 = || {
        runs(|it| it.is_ascii_hexdigit() || it == ':').find_map(|run| {
            let text = &line[run.clone()];
            // Java writes "Unsafe::get" and "18:07:02".
            if text.matches(':').count() < 4 {
                return None;
            }
            // The port can come right after it.
            let texts = [Some(text), text.rsplit_once(':').map(|it| it.0)];
            texts.into_iter().flatten().find_map(|text| {
                let found: Ipv6Addr = text.parse().ok()?;
                let is_common = found.is_loopback() || found.is_unspecified();
                (!is_common).then(|| run.start..run.start + text.len())
            })
        })
    };
    v4.or_else(v6)
}

/// Where a device with its owner's name is, e.g., "Steve’s AirPods Max".
fn owned_device(line: &str) -> Option<Range<usize>> {
    ["’s ", "'s "].iter().find_map(|owns| {
        line.match_indices(owns).find_map(|(middle, _)| {
            let rest = &line[middle + owns.len()..];
            let product = PRODUCTS.iter().find(|it| rest.starts_with(**it))?;
            let word_end = |start: usize| {
                let end = rest[start..].find(|it: char| !it.is_alphanumeric());
                end.map_or(rest.len(), |it| start + it)
            };
            let mut end = word_end(product.len());
            // More of the name starts with a capital letter or a number, like the words
            // before it.
            let is_more = |it: char| it.is_uppercase() || it.is_numeric();
            while let Some(more) = rest[end..].strip_prefix(' ')
                && more.starts_with(is_more)
            {
                end = word_end(end + 1);
            }

            let is_outside = |it: char| it.is_whitespace() || "'\"([:=".contains(it);
            let word = |end: usize| {
                let start = line[..end].rfind(is_outside);
                start.map_or(0, |it| line.ceil_char_boundary(it + 1))
            };
            let mut start = word(middle);
            while line[..start].ends_with(' ') {
                let earlier = word(start - 1);
                if !line[earlier..].starts_with(char::is_uppercase) {
                    break;
                }
                start = earlier;
            }
            Some(start..middle + owns.len() + end)
        })
    })
}

#[cfg(test)]
mod test_redactor {
    use directories::BaseDirs;

    use super::Redactor;
    use crate::account::Secret;

    #[test]
    fn hides_the_token_and_the_home_folder() {
        let redactor = Redactor::new(Some(&Secret::new("abc.def")), &[]);
        let dirs = BaseDirs::new().unwrap();
        let text = format!("--accessToken abc.def in {}/x", dirs.home_dir().display());
        assert_eq!(redactor.apply(text), "--accessToken <token> in ~/x");
        assert_eq!(redactor.apply("nothing here".into()), "nothing here");
    }

    #[test]
    fn an_empty_token_hides_nothing() {
        let redactor = Redactor::new(Some(&Secret::new("")), &[]);
        assert_eq!(redactor.apply("abc".into()), "abc");
    }

    #[test]
    fn hides_devices() {
        for (text, expected) in [
            (
                "OpenAL initialized on device Steve’s AirPods Max",
                "OpenAL initialized on device <device>",
            ),
            (
                "OpenAL initialized on device OpenAL Soft on Speakers (Steve)",
                "OpenAL initialized on device OpenAL Soft on <device>",
            ),
            (
                "<![CDATA[OpenAL initialized on device AirPods von Steve]]></log4j:Message>",
                "<![CDATA[OpenAL initialized on device <device>]]></log4j:Message>",
            ),
            (
                "[voicechat] Failed to open microphone 'Steve's cans', falling back to default",
                "[voicechat] Failed to open microphone '<device>', falling back to default",
            ),
            (
                "System default speaker has changed to 'Steve'",
                "System default speaker has changed to '<device>'",
            ),
            (
                "Speaker 'a b' was disconnected",
                "Speaker '<device>' was disconnected",
            ),
            ("found [Steve’s iPhone Microphone]", "found [<device>]"),
            (
                "Steve’s iPhone 17 was disconnected",
                "<device> was disconnected",
            ),
            ("uses Steve Miller's MacBook Pro.", "uses <device>."),
            ("سماعة سعيد’s AirPods", "سماعة <device>"),
        ] {
            let redactor = Redactor::new(None, &[]);
            assert_eq!(redactor.apply(text.into()), expected);
            // Uploading a log hides everything again.
            assert_eq!(redactor.apply(expected.into()), expected);
        }
    }

    #[test]
    fn remembers_devices() {
        let redactor = Redactor::new(None, &[]);
        let text = "first Studio (Steve)\nOpenAL initialized on device Studio (Steve)\n";
        let expected = "first <device>\nOpenAL initialized on device <device>\n";
        assert_eq!(redactor.apply(text.into()), expected);
        assert_eq!(
            redactor.apply("lost Studio (Steve)!".into()),
            "lost <device>!"
        );
    }

    #[test]
    fn keeps_what_only_looks_like_a_device() {
        for text in [
            "Failed to open microphone '', falling back to default microphone",
            "OpenAL microphones are not properly supported on this platform",
            "Diorama listens on chunky:border for Chunky Border's border",
            "Player's Backpack 1.2 on Mac OS X",
            "loaded Bob's Machines and Macaw's Bridges",
            "Using graphics device: Apple M4 Pro (APPLE)",
        ] {
            assert_eq!(Redactor::new(None, &[]).apply(text.into()), text);
        }
    }

    #[test]
    fn hides_the_account_and_the_user() {
        let account = "0123456789abcdef0123456789abcdef".to_owned();
        let redactor = Redactor {
            user: Some("steve".into()),
            ..Redactor::new(None, &[account])
        };
        for (text, expected) in [
            (
                "UUID of player Steve is 01234567-89ab-cdef-0123-456789abcdef",
                "UUID of player Steve is <account>",
            ),
            (
                "--uuid 0123456789abcdef0123456789abcdef",
                "--uuid <account>",
            ),
            (
                "user.name=steve, steves and /tmp/steve/x",
                "user.name=<user>, steves and /tmp/<user>/x",
            ),
        ] {
            assert_eq!(redactor.apply(text.into()), expected);
        }
    }

    #[test]
    fn hides_addresses() {
        let redactor = Redactor::new(None, &[]);
        for (text, expected) in [
            (
                "Connecting to 84.12.3.4, 25565",
                "Connecting to <address>, 25565",
            ),
            (
                "Steve[/84.12.3.4:51000] logged in",
                "Steve[/<address>:51000] logged in",
            ),
            (
                "lost /[2a02:8071:1:2:3:4:5:6]:25565",
                "lost /[<address>]:25565",
            ),
            ("lost /2a02:8071:1:2:3:4:5:6:25565", "lost /<address>:25565"),
            ("address fe80::1:2:3%en0.", "address <address>%en0."),
        ] {
            assert_eq!(redactor.apply(text.into()), expected);
        }
        for text in [
            "Local server at 127.0.0.1:25565 and /0:0:0:0:0:0:0:1:25565",
            "- lithium 0.15.1.2",
            "KosmicKrisp vulkan-sdk-1.4.37.0, 5 more",
            "[18:07:02] sun.misc.Unsafe::putFloat, Cafe::Bad",
            "Connecting to hypixel.net, 25565",
        ] {
            assert_eq!(redactor.apply(text.into()), text);
        }
    }
}
