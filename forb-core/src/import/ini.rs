//! INI files as Qt writes them, which Prism Launcher uses.

use std::collections::HashMap;

/// Reads the settings that Qt wrote into an INI file:
/// <https://doc.qt.io/qt-6/qsettings.html#Format-enum>
/// Only the ones outside of sections, or in "General", which is the same to Qt.
pub(super) fn parse(text: &str) -> HashMap<String, String> {
    let mut values = HashMap::new();
    let mut general = true;
    for line in text.lines().map(str::trim) {
        if let Some(section) = line.strip_prefix('[') {
            general = section.trim_end_matches(']') == "General";
        } else if general
            && !line.starts_with([';', '#'])
            && let Some((name, value)) = line.split_once('=')
        {
            values.insert(name.trim().to_owned(), unescaped(value.trim()));
        }
    }

    values
}

/// Turns the escapes in a value back into letters.
fn unescaped(value: &str) -> String {
    let quoted = value.strip_prefix('"').and_then(|it| it.strip_suffix('"'));
    let mut rest = quoted.unwrap_or(value).chars().peekable();
    // Qt 5 writes the two halves of an emoji one by one.
    let mut text = Vec::new();
    let push = |text: &mut Vec<u16>, letter: char| {
        text.extend_from_slice(letter.encode_utf16(&mut [0; 2]));
    };
    while let Some(letter) = rest.next() {
        if letter != '\\' {
            push(&mut text, letter);
            continue;
        }
        match rest.next() {
            Some('n') => push(&mut text, '\n'),
            Some('r') => push(&mut text, '\r'),
            Some('t') => push(&mut text, '\t'),
            // As many hex digits as there are.
            Some('x') => {
                let mut code = 0_u32;
                while let Some(digit) = rest.peek().and_then(|it| it.to_digit(16)) {
                    code = code.wrapping_mul(16).wrapping_add(digit);
                    rest.next();
                }
                text.extend(u16::try_from(code));
            }
            Some(other) => push(&mut text, other),
            None => {}
        }
    }

    char::decode_utf16(text).flatten().collect()
}

/// Splits a command line like a shell, with quotes and backslashes.
pub(super) fn split_arguments(line: &str) -> Vec<String> {
    let mut arguments = Vec::new();
    let mut current: Option<String> = None;
    let mut quote = None;
    let mut letters = line.chars().peekable();
    while let Some(letter) = letters.next() {
        match (letter, quote) {
            // Windows has them in paths too, where they don't change the next letter.
            ('\\', _) => {
                let special = |it: &char| matches!(it, '\\' | '"' | '\'') || it.is_whitespace();
                let next = letters.next_if(special).unwrap_or('\\');
                current.get_or_insert_default().push(next);
            }
            (letter, Some(open)) if letter == open => quote = None,
            ('"' | '\'', None) => {
                quote = Some(letter);
                current.get_or_insert_default();
            }
            (letter, None) if letter.is_whitespace() => arguments.extend(current.take()),
            (letter, _) => current.get_or_insert_default().push(letter),
        }
    }

    arguments.extend(current);
    arguments
}

#[cfg(test)]
mod test_ini {
    use super::{parse, split_arguments};

    #[test]
    fn keeps_windows_paths() {
        let line = r#"-Da=C:\Games\x "-Db=C:\Program Files\y" a\ b"#;
        let expected = [r"-Da=C:\Games\x", r"-Db=C:\Program Files\y", "a b"];
        assert_eq!(split_arguments(line), expected);
    }

    #[test]
    fn reads_what_qt_writes() {
        let values = parse(
            "[General]\nname=عالم مو\nJvmArgs=\"-Da=b,c -Xmx4G\"\nnotes=a\\nb \\x639 \\xd83d\\xde00\n\
             Env=\"{\\\"A\\\":\\\"1\\\"}\"\nempty=\n; a comment\n\n[UI]\nname=wrong\n",
        );
        for (name, value) in [
            ("name", "عالم مو"),
            ("JvmArgs", "-Da=b,c -Xmx4G"),
            ("notes", "a\nb ع 😀"),
            ("Env", r#"{"A":"1"}"#),
            ("empty", ""),
        ] {
            assert_eq!(values.get(name).map(String::as_str), Some(value), "{name}");
        }
        assert_eq!(values.len(), 5);
    }

    #[test]
    fn reads_files_without_sections() {
        let values = parse("InstanceType=OneSix\nname=Old one\nOverrideMemory=true\n");
        assert_eq!(values["name"], "Old one");
        assert_eq!(values["OverrideMemory"], "true");
    }

    #[test]
    fn splits_arguments() {
        for (line, expected) in [
            ("", vec![]),
            ("  -Xmx4G   -Da=b ", vec!["-Xmx4G", "-Da=b"]),
            ("-Da=\"b c\" 'd e'f", vec!["-Da=b c", "d ef"]),
            ("a\\ b \"\"", vec!["a b", ""]),
        ] {
            assert_eq!(split_arguments(line), expected, "{line}");
        }
    }
}
