//! A dialog that says why a mod is in an instance.

use forb_core::{InstanceContent, Mod};
use gpui_kit::{component::WindowExt, *};

use crate::{texts::texts, ui, widgets};

/// Shows where a mod came from, and what needs it.
pub(crate) fn show(found: &Mod, content: &InstanceContent, window: &mut Window, cx: &mut App) {
    let texts = texts(cx);
    let from = match &found.origin {
        Some(origin) => (texts.files.came_from)(&origin.platform.to_string()),
        None => texts.files.came_from_nowhere.into(),
    };
    let pack = found.pack.as_ref().map(|it| (texts.files.came_with)(it));
    let (needs, needed_by) = (found.needs.clone(), found.needed_by.clone());
    let description = found.description.clone();
    let is_lonely = needed_by.is_empty() && content.mods.len() > 1;
    let title = found.name.clone();
    window.open_dialog(cx, move |dialog, _, cx| {
        let list = |name: &'static str, mods: &[String]| {
            (!mods.is_empty()).then(|| {
                div()
                    .child(widgets::note(name, cx))
                    .child(widgets::paragraph(mods.join(", "), cx))
            })
        };
        let lonely = is_lonely.then(|| widgets::paragraph(texts.files.needed_by_none, cx));
        let description = description.clone().map(|text| {
            let short: String = text.chars().take(400).collect();
            widgets::quiet(short, cx)
        });
        let origin = pack.iter().chain([&from]).cloned();
        ui::framed(dialog, title.clone(), px(460.), cx).child(
            div()
                .py(px(8.))
                .flex()
                .flex_col()
                .gap(px(14.))
                .children(description)
                .children(list(texts.files.needed_by, &needed_by))
                .children(lonely)
                .children(list(texts.files.needs_these, &needs))
                .child(widgets::facts(origin, cx)),
        )
    });
}
