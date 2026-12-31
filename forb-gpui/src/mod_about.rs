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

/// Asks before `work` moves the files called `names` to the Trash, also saying which mods
/// need the ones that `is_removed` names.
pub(crate) fn ask_to_remove(
    content: &InstanceContent,
    names: &[String],
    is_removed: impl Fn(&Mod) -> bool,
    work: impl Fn(&mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let removed = content.mods.iter().filter(|it| is_removed(it));
    let mut needing: Vec<_> = removed.flat_map(|it| it.needed_by.clone()).collect();
    needing.sort_by_key(|it| it.to_lowercase());
    needing.dedup();
    needing.retain(|name| {
        content
            .mods
            .iter()
            .any(|it| it.name == *name && !is_removed(it))
    });
    if needing.is_empty() {
        ui::ask_to_trash(names, move |_, cx| work(cx), window, cx);
        return;
    }
    let texts = texts(cx);
    ui::confirm(
        texts.files.remove_question,
        (texts.files.remove_needed)(&needing.join(", ")),
        texts.common.move_to_trash,
        ui::Risk::Dangerous,
        move |_, cx| work(cx),
        window,
        cx,
    );
}
