//! Text in every style that pages use, and paragraphs from right to left.

use gpui_kit::{
    base::LayoutDirection,
    component::{ActiveTheme, tooltip::Tooltip},
    *,
};

use super::row;
use crate::{
    full_text::{full_text, shortened},
    theme::{ARABIC_PIXEL_FONT, HEADING_FONT, PIXEL_FONT, RADIUS, look, text_size},
};

/// How high a line of a log is.
pub(crate) const LOG_LINE_HEIGHT: Pixels = px(18.);

/// A name in one line, which shows all of itself on hover if it's cut off.
pub(crate) fn name(text: impl Into<SharedString>) -> Div {
    div()
        .truncate()
        .font_weight(FontWeight::SEMIBOLD)
        .child(full_text(text.into()))
}

/// Shows `text` when the pointer is on something.
pub(crate) fn tooltip(
    text: impl Into<SharedString>,
) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let text = text.into();
    move |window, cx| Tooltip::new(text.clone()).build(window, cx)
}

/// The title of a page, right on the background.
pub(crate) fn title(text: impl Into<SharedString>, cx: &App) -> Div {
    pixels(40., text).text_color(look(cx).title)
}

/// Text in the pixel font.
pub(crate) fn pixels(size: f32, text: impl Into<SharedString>) -> Div {
    let text = text.into();
    let (font, bigger) = if text.contains(is_rtl) {
        ARABIC_PIXEL_FONT
    } else {
        (PIXEL_FONT, 1.)
    };
    div()
        .font_family(font)
        .font_weight(if bigger > 1. {
            FontWeight::BOLD
        } else {
            FontWeight::SEMIBOLD
        })
        .text_size(text_size(size * bigger))
        .line_height(text_size(size * 1.15))
        .child(full_text(text))
}

/// The title of a part of a page.
pub(crate) fn subtitle(text: impl Into<SharedString>) -> Div {
    heading(16., text)
}

/// Text in the font of names and headings.
pub(crate) fn heading(size: f32, text: impl Into<SharedString>) -> Div {
    let size = text_size(size);
    div()
        .font_family(HEADING_FONT)
        .font_weight(FontWeight::SEMIBOLD)
        .text_size(size)
        .line_height(size * 1.4)
        .child(full_text(text))
}

/// Quiet text on one line.
pub(crate) fn note(text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .text_size(text_size(12.))
        .text_color(cx.theme().muted_foreground)
        .child(full_text(text))
}

/// The first line of a longer text, which shows all of itself under the pointer.
pub(crate) fn first_line(text: &str, cx: &App) -> Div {
    let line = text.lines().map(str::trim).find(|it| !it.is_empty());
    div()
        .text_size(text_size(12.))
        .text_color(cx.theme().muted_foreground)
        .truncate()
        .child(shortened(
            line.unwrap_or_default().to_owned(),
            text.trim().to_owned(),
        ))
}

/// Short quiet texts with dots between them, whose order stays the same in every language.
pub(crate) fn facts(facts: impl IntoIterator<Item = String>, cx: &App) -> Div {
    let facts = facts.into_iter().enumerate().flat_map(|(index, fact)| {
        let dot = (index > 0).then(|| div().flex_none().child("·"));
        [dot, Some(div().min_w_0().truncate().child(full_text(fact)))]
    });
    row(cx)
        .gap(px(5.))
        .text_size(text_size(12.))
        .text_color(cx.theme().muted_foreground)
        .children(facts.flatten())
}

/// Text with several lines, laid out part by part since GPUI mixes up the lines of
/// right-to-left text.
pub(crate) fn paragraph(text: impl Into<SharedString>, cx: &App) -> Div {
    let text = text.into();
    if !LayoutDirection::global(cx).is_rtl() || !text.contains(is_rtl) {
        return div().child(text);
    }

    let text_parts = parts(&text).into_iter().map(|(text, mark)| {
        // Windows puts a mark after a word on the wrong side without the invisible one.
        let text = if cfg!(windows) && text.contains(is_rtl) {
            format!("{text}\u{200f}")
        } else {
            text
        };
        // Otherwise the mark would end up on the wrong side of a foreign name.
        let line = div().flex().flex_row_reverse().child(text);
        line.children((!mark.is_empty()).then_some(mark))
    });
    div()
        .flex()
        .flex_row_reverse()
        .flex_wrap()
        .gap_x(px(4.))
        .children(text_parts)
}

/// Whether a letter is from a language that's written from right to left.
pub(crate) fn is_rtl(letter: char) -> bool {
    matches!(letter, '\u{590}'..='\u{8ff}' | '\u{fb1d}'..='\u{fdff}' | '\u{fe70}'..='\u{feff}')
}

/// Splits right-to-left text into words and foreign names, with the mark after them on its
/// own.
fn parts(text: &str) -> Vec<(String, String)> {
    /// The most bytes of joined foreign words, as longer ones couldn't wrap.
    const LONGEST: usize = 32;
    let is_mark = |it: char| ".,:;!?،؛؟".contains(it);

    let mut parts: Vec<(String, String)> = Vec::new();
    // A path between these marks stays together, whatever it has in it.
    if let Some((before, rest)) = text.split_once('\u{2066}')
        && let Some((path, after)) = rest.split_once('\u{2069}')
    {
        let words = after.trim_start_matches(is_mark);
        let mark = &after[..after.len() - words.len()];
        parts.extend(self::parts(before));
        parts.push((path.into(), mark.into()));
        parts.extend(self::parts(words));
        return parts;
    }
    let mut last_is_foreign = false;
    for word in text.split_whitespace() {
        let name = word.trim_end_matches(is_mark);
        let mark = &word[name.len()..];
        let is_foreign = !name.is_empty() && !name.contains(is_rtl);
        match parts.last_mut() {
            Some((last, last_mark))
                if is_foreign
                    && last_is_foreign
                    && last_mark.is_empty()
                    && last.len() + name.len() < LONGEST =>
            {
                last.push(' ');
                last.push_str(name);
                last_mark.push_str(mark);
            }
            _ if is_foreign => parts.push((name.into(), mark.into())),
            _ => parts.push((word.into(), String::new())),
        }
        last_is_foreign = is_foreign;
    }
    parts
}

/// A longer explanation in small, quiet letters.
pub(crate) fn hint(text: impl Into<SharedString>, cx: &App) -> Div {
    quiet(text, cx).text_size(text_size(12.))
}

/// A paragraph that matters less than what's around it.
pub(crate) fn quiet(text: impl Into<SharedString>, cx: &App) -> Div {
    paragraph(text, cx).text_color(cx.theme().muted_foreground)
}

/// The box around the lines of a log.
pub(crate) fn log_box(cx: &App) -> Div {
    log_text_box(cx)
        .px(px(14.))
        .py(px(10.))
        .rounded(RADIUS)
        .bg(look(cx).well)
}

/// The space for the lines of a log, which are always left to right.
pub(crate) fn log_text_box(cx: &App) -> Div {
    div()
        .flex_1()
        .min_h_0()
        .overflow_hidden()
        .text_left()
        .font_family(cx.theme().mono_font_family.clone())
        .text_size(text_size(12.))
        .line_height(LOG_LINE_HEIGHT)
}

/// A line of a log, with spaces for tabs since GPUI gives them no width.
pub(crate) fn log_text(line: &str) -> SharedString {
    line.replace('\t', "    ").into()
}

/// The letter that stands for a player.
pub(crate) fn first_letter(name: &str) -> SharedString {
    let letter = name.chars().next().map(|it| it.to_uppercase().to_string());
    letter.unwrap_or_default().into()
}

#[cfg(test)]
mod test_widgets {
    use super::parts;

    #[test]
    fn keeps_foreign_names_together() {
        let found = parts("بعد: Chat Heads, Cloth Config، +3 في Minecraft.");
        let found: Vec<_> = found
            .iter()
            .map(|(text, mark)| (text.as_str(), mark.as_str()))
            .collect();
        let expected = [
            ("بعد:", ""),
            ("Chat Heads", ","),
            ("Cloth Config", "،"),
            ("+3", ""),
            ("في", ""),
            ("Minecraft", "."),
        ];
        assert_eq!(found, expected);

        let found = parts("خطأ في \u{2066}/a b/Forb data/x.kdl\u{2069}، السطر 4: x");
        let expected = ["خطأ", "في", "/a b/Forb data/x.kdl", "السطر", "4", "x"];
        assert_eq!(found.iter().map(|it| &it.0).collect::<Vec<_>>(), expected);
        assert_eq!(found[2].1, "،");
    }
}
