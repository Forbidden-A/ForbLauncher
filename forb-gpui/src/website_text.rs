//! The texts of websites, whose pictures can be enlarged.

use forb_core::PageText;
use gpui_kit::{component::text::TextView, *};

use crate::dialogs::viewer::{self, Shown, Source};

/// A text of a website, where a click on a picture enlarges it.
pub(crate) fn website_text(id: String, text: &PageText) -> TextView {
    let id = SharedString::from(id);
    let (text, pictures) = match text {
        PageText::Markdown(text) => {
            let (text, pictures) = link_pictures(text, true);
            (TextView::markdown(id, text), pictures)
        }
        PageText::Html(text) => {
            let (text, pictures) = link_pictures(text, false);
            (TextView::html(id, text), pictures)
        }
    };
    text.selectable(true)
        .on_link_click(move |link, _, window, cx| {
            let Some(index) = pictures.iter().position(|it| *it == **link) else {
                cx.open_url(link);
                return;
            };
            let shown = pictures.iter().map(|address| Shown {
                source: Source::Website(address.clone()),
                title: None,
            });
            viewer::show(shown.collect(), index, window, cx);
        })
}

/// Makes every picture that leads nowhere a link to itself, and lists these pictures.
fn link_pictures(text: &str, is_markdown: bool) -> (String, Vec<String>) {
    let mut linked = String::with_capacity(text.len());
    let mut pictures = Vec::new();
    let mut rest = text;
    // Whether the text is inside of a link or code at the moment.
    let (mut in_link, mut in_code) = (false, false);
    while let Some(letter) = rest.chars().next() {
        if letter == '`' && is_markdown {
            in_code = !in_code;
        }
        if letter == '<' {
            in_link = (in_link || starts_with(rest, "<a ")) && !starts_with(rest, "</a>");
        }
        let is_free = !in_code && !in_link;
        let found = match letter {
            '!' if is_markdown && is_free && !linked.ends_with('[') => {
                markdown_picture(rest).map(|(all, url)| (all, url, format!("[{all}]({url})")))
            }
            '<' if is_free => html_picture(rest)
                .map(|(all, url)| (all, url, format!("<a href=\"{url}\">{all}</a>"))),
            _ => None,
        };
        let Some((all, url, link)) = found else {
            linked.push(letter);
            rest = &rest[letter.len_utf8()..];
            continue;
        };
        linked.push_str(&link);
        pictures.push(url.to_owned());
        rest = &rest[all.len()..];
    }
    (linked, pictures)
}

/// Whether `text` starts with `start`, in small or capital letters.
fn starts_with(text: &str, start: &str) -> bool {
    let begin = text.get(..start.len());
    begin.is_some_and(|it| it.eq_ignore_ascii_case(start))
}

/// "![name](address)" at the start of `text`, and its address.
fn markdown_picture(text: &str) -> Option<(&str, &str)> {
    let name = text.strip_prefix("![")?;
    let (name, inside) = name.split_once("](")?;
    let (inside, _) = inside.split_once(')')?;
    if name.contains(['[', ']', '\n']) || inside.contains('\n') {
        return None;
    }
    let url = inside
        .split_whitespace()
        .next()
        .filter(|it| is_address(it))?;
    let length = "![".len() + name.len() + "](".len() + inside.len() + ")".len();
    Some((&text[..length], url))
}

/// "<img src="address">" at the start of `text`, and its address.
fn html_picture(text: &str) -> Option<(&str, &str)> {
    if !starts_with(text, "<img") {
        return None;
    }
    let tag = &text[..=text.find('>')?];
    let (_, from) = tag.split_once("src=")?;
    let quote = from.chars().next().filter(|it| matches!(it, '"' | '\''))?;
    let (url, _) = from[1..].split_once(quote)?;
    is_address(url).then_some((tag, url))
}

/// Whether `text` is only an address without anything odd in it.
fn is_address(text: &str) -> bool {
    text.starts_with("https://") && !text.contains(['"', '<', '>', '('])
}

#[cfg(test)]
mod test_website_text {
    use super::link_pictures;

    #[test]
    fn links_pictures_to_themselves() {
        let (text, pictures) = link_pictures("é ![A b](https://a.b/c.png \"t\") x", true);
        assert_eq!(
            text,
            "é [![A b](https://a.b/c.png \"t\")](https://a.b/c.png) x"
        );
        assert_eq!(pictures, ["https://a.b/c.png"]);

        let image = "<IMG width=3 src='https://a.b/d.png'>";
        let (text, pictures) = link_pictures(image, false);
        assert_eq!(text, format!("<a href=\"https://a.b/d.png\">{image}</a>"));
        assert_eq!(pictures, ["https://a.b/d.png"]);
    }

    #[test]
    fn leaves_everything_else() {
        let texts = [
            "[![A](https://a.b/c.png)](https://d.e)",
            "`![A](https://a.b/c.png)`",
            "<a href=\"x\"><b><img src=\"https://a.b/c.png\"></b></a>",
            "![A](c.png) ![",
            "Hey! [a](https://b.c) <img",
        ];
        for text in texts {
            let (same, pictures) = link_pictures(text, true);
            assert_eq!(same, text);
            assert!(pictures.is_empty());
        }
    }
}
