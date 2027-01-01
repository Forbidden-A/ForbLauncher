//! Reading a game's output as log entries.

use std::{
    borrow::Cow,
    mem,
    time::{Duration, SystemTime},
};

use quick_xml::{Reader, XmlVersion, events::Event};

/// How big an event can get before its lines are kept as plain text.
const MAX_EVENT_BYTES: usize = 1024 * 1024;

/// How serious a log entry is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameLogLevel {
    Trace,
    Debug,
    Info,
    Warn,
    Error,
    Fatal,
}

impl GameLogLevel {
    const ALL: [Self; 6] = [
        Self::Trace,
        Self::Debug,
        Self::Info,
        Self::Warn,
        Self::Error,
        Self::Fatal,
    ];

    /// The level in a line of a log file, if it's a problem, e.g., "[main/WARN]: Oh".
    pub fn problem_in(line: &str) -> Option<Self> {
        let problems = [
            ("/WARN]", Self::Warn),
            ("/ERROR]", Self::Error),
            ("/FATAL]", Self::Fatal),
        ];
        let found = problems.into_iter().find(|(name, _)| line.contains(name));
        found.map(|it| it.1)
    }

    /// Whether it's a warning or worse.
    pub fn is_problem(self) -> bool {
        matches!(self, Self::Warn | Self::Error | Self::Fatal)
    }

    /// How logs write it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Trace => "TRACE",
            Self::Debug => "DEBUG",
            Self::Info => "INFO",
            Self::Warn => "WARN",
            Self::Error => "ERROR",
            Self::Fatal => "FATAL",
        }
    }

    /// The level that logs write as `name`.
    fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|it| it.name() == name)
    }
}

/// Which part of the game wrote a log entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameLogSource {
    pub level: GameLogLevel,
    /// Usually a class, e.g., "net.minecraft.client.Minecraft".
    pub logger: String,
    /// e.g., "Render thread".
    pub thread: String,
}

/// One thing the game wrote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameLogEntry {
    /// Counts up from 0 for each game.
    pub number: u64,
    pub time: SystemTime,
    /// `None` for plain text, e.g., from Java itself.
    pub source: Option<GameLogSource>,
    /// Can have several lines, e.g., a stack trace.
    pub text: String,
}

/// An entry before it has a number.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Parsed {
    pub(super) time: Option<SystemTime>,
    pub(super) source: Option<GameLogSource>,
    pub(super) text: String,
}

impl Parsed {
    /// An entry that's only text, without a time or source.
    fn plain(text: String) -> Self {
        Self {
            time: None,
            source: None,
            text,
        }
    }
}

/// Turns the XML events that Mojang's log config writes into entries.
#[derive(Debug, Default)]
pub(super) struct LogParser {
    /// Lines of an event that hasn't ended.
    event: String,
}

/// `line` without codes for colours, like "ESC[31m", and without letters that nobody sees
/// but that turn the text around.
fn readable(line: &str) -> Cow<'_, str> {
    let is_hidden = |it: char| matches!(it, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    if !line.contains(|it| it == '\u{1b}' || is_hidden(it)) {
        return line.into();
    }
    let mut text = String::new();
    let mut letters = line.chars().peekable();
    while let Some(letter) = letters.next() {
        if letter == '\u{1b}' {
            if letters.next_if_eq(&'[').is_some() {
                // The code ends with its first letter.
                for _ in letters.by_ref().take_while(|it| !it.is_ascii_alphabetic()) {}
            }
        } else if !is_hidden(letter) {
            text.push(letter);
        }
    }
    text.into()
}

impl LogParser {
    /// Adds a line without its line break, returning what it completed.
    pub(super) fn push(&mut self, line: &str) -> Vec<Parsed> {
        let line = &readable(line);
        let mut done = Vec::new();
        // Newer versions of the game indent their events.
        let start = line.trim_start();
        if start.starts_with("<log4j:Event ") {
            done.extend(self.finish());
            self.event.push_str(start);
        } else if self.event.is_empty() {
            return vec![Parsed::plain(line.to_string())];
        } else {
            self.event.push('\n');
            self.event.push_str(line);
        }

        if line.ends_with("</log4j:Event>")
            && let Some(parsed) = parse_event(&self.event)
        {
            self.event.clear();
            done.push(parsed);
        } else if self.event.len() > MAX_EVENT_BYTES {
            done.extend(self.finish());
        }

        done
    }

    /// Gives up on an event that never ended, and returns it as plain text.
    pub(super) fn finish(&mut self) -> Option<Parsed> {
        (!self.event.is_empty()).then(|| Parsed::plain(mem::take(&mut self.event)))
    }
}

/// Reads one `<log4j:Event>`, or `None` if it isn't complete.
fn parse_event(xml: &str) -> Option<Parsed> {
    let mut reader = Reader::from_str(xml);
    let Event::Start(event) = reader.read_event().ok()? else {
        return None;
    };
    let attribute = |name: &str| {
        let attribute = event.try_get_attribute(name).ok()??;
        Some(
            attribute
                .normalized_value(XmlVersion::Implicit1_0)
                .ok()?
                .into_owned(),
        )
    };
    let source = GameLogSource {
        level: GameLogLevel::from_name(&attribute("level")?)?,
        logger: attribute("logger")?,
        thread: attribute("thread")?,
    };
    let time = attribute("timestamp")
        .and_then(|millis| millis.parse().ok())
        .and_then(|millis| SystemTime::UNIX_EPOCH.checked_add(Duration::from_millis(millis)));

    let mut message = String::new();
    let mut throwable = String::new();
    let mut inside = None;
    let mut depth = 1;
    while depth > 0 {
        match reader.read_event().ok()? {
            Event::Start(start) => {
                depth += 1;
                inside = match start.name().as_ref() {
                    "log4j:Message" => Some(&mut message),
                    "log4j:Throwable" => Some(&mut throwable),
                    _ => None,
                };
            }
            Event::End(_) => {
                depth -= 1;
                inside = None;
            }
            Event::CData(data) => {
                if let Some(text) = &mut inside {
                    text.push_str(&data);
                }
            }
            Event::GeneralRef(reference) => {
                // log4j splits a "]]>" in the text as "]]>]]&gt;<![CDATA[".
                if let Some(text) = &mut inside
                    && &*reference == "gt"
                {
                    text.push('>');
                }
            }
            Event::Text(plain) => {
                if let Some(text) = &mut inside {
                    text.push_str(&plain);
                }
            }
            Event::Eof => return None,
            _ => {}
        }
    }

    let mut text = message;
    let throwable = throwable.trim_end();
    if !throwable.is_empty() {
        text.push('\n');
        text.push_str(throwable);
    }
    Some(Parsed {
        time,
        source: Some(source),
        text,
    })
}

#[cfg(test)]
mod test_log {
    use std::time::{Duration, SystemTime};

    use super::{GameLogLevel, LogParser, MAX_EVENT_BYTES, Parsed};

    fn parse(output: &str) -> Vec<Parsed> {
        let mut parser = LogParser::default();
        let mut parsed: Vec<_> = output.lines().flat_map(|line| parser.push(line)).collect();
        parsed.extend(parser.finish());
        parsed
    }

    fn texts(output: &str) -> Vec<String> {
        parse(output).into_iter().map(|it| it.text).collect()
    }

    const EVENT: &str = r#"<log4j:Event logger="net.minecraft.client.main.Main" timestamp="1766613252640" level="WARN" thread="Worker &lt;1&gt;">
  <log4j:Message><![CDATA[Hello <there> & bye]]></log4j:Message>
</log4j:Event>"#;

    #[test]
    fn leaves_out_codes() {
        assert_eq!(
            texts("\u{1b}[31;1mred\u{1b}[m and \u{202e}back"),
            ["red and back"]
        );
    }

    #[test]
    fn reads_an_event() {
        let [entry] = parse(EVENT).try_into().unwrap();
        let source = entry.source.unwrap();

        assert_eq!(entry.text, "Hello <there> & bye");
        assert_eq!(source.level, GameLogLevel::Warn);
        assert_eq!(source.logger, "net.minecraft.client.main.Main");
        assert_eq!(source.thread, "Worker <1>");
        assert_eq!(
            entry.time,
            Some(SystemTime::UNIX_EPOCH + Duration::from_millis(1_766_613_252_640))
        );
    }

    /// As 26.4 writes them.
    #[test]
    fn reads_indented_events() {
        let output = r#"  <log4j:Event logger="FabricLoader" timestamp="1" level="INFO" thread="main">
    <log4j:Message><![CDATA[Loading 2 mods:
	- java 25
	- minecraft 26.4]]></log4j:Message>
  </log4j:Event>
  <log4j:Event logger="a" timestamp="2" level="INFO" thread="Render thread">
    <log4j:Message><![CDATA[Environment[name=PROD]]]></log4j:Message>
  </log4j:Event>"#;
        assert!(parse(output).iter().all(|entry| entry.source.is_some()));
        assert_eq!(
            texts(output),
            [
                "Loading 2 mods:\n\t- java 25\n\t- minecraft 26.4",
                "Environment[name=PROD]"
            ]
        );
    }

    #[test]
    fn plain_lines_stay_plain() {
        let output = format!("[LWJGL] hi\n{EVENT}\n\nbye");
        let entries = parse(&output);
        assert_eq!(
            texts(&output),
            ["[LWJGL] hi", "Hello <there> & bye", "", "bye"]
        );
        assert!(entries[0].source.is_none() && entries[1].source.is_some());
    }

    #[test]
    fn stack_trace_follows_the_message() {
        let output = r#"<log4j:Event logger="a" timestamp="1" level="ERROR" thread="b">
  <log4j:Message><![CDATA[Oh no
second line]]></log4j:Message>
  <log4j:Throwable><![CDATA[java.lang.Exception: x
	at a.b(c.java:1)
]]></log4j:Throwable>
</log4j:Event>"#;
        assert_eq!(
            texts(output),
            ["Oh no\nsecond line\njava.lang.Exception: x\n\tat a.b(c.java:1)"]
        );
    }

    /// Someone can type these in chat.
    #[test]
    fn markup_in_a_message() {
        let event = |message: &str| {
            format!(
                "<log4j:Event logger=\"a\" timestamp=\"1\" level=\"INFO\" thread=\"b\">\n  \
                 <log4j:Message><![CDATA[{message}]]></log4j:Message>\n</log4j:Event>"
            )
        };
        assert_eq!(texts(&event("a]]>]]&gt;<![CDATA[b")), ["a]]>b"]);
        assert_eq!(
            texts(&event("x\n</log4j:Event>\ny")),
            ["x\n</log4j:Event>\ny"]
        );
    }

    #[test]
    fn broken_event_is_plain_and_the_next_one_works() {
        let entries = parse(&format!(
            "<log4j:Event logger=\"a\" timestamp=\"1\" level=\"INFO\" thread=\"b\">\nlost\n{EVENT}"
        ));
        assert_eq!(entries.len(), 2);
        assert!(entries[0].source.is_none() && entries[0].text.ends_with("lost"));
        assert!(entries[1].source.is_some());
    }

    #[test]
    fn endless_event_is_given_up() {
        let mut parser = LogParser::default();
        assert!(parser.push("<log4j:Event logger=\"a\">").is_empty());
        assert_eq!(parser.push(&"x".repeat(MAX_EVENT_BYTES)).len(), 1);
        assert_eq!(parser.push("next").len(), 1);
    }
}
