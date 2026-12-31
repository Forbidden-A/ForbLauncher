//! A dialog that asks what a copy of an instance takes along.

use forb_core::{CopyParts, InstanceId};
use gpui_kit::{
    component::{checkbox::Checkbox, input::Input},
    *,
};

use crate::{store::Store, texts::texts, ui, widgets};

/// Asks for the name of the copy and what it takes along.
pub(crate) fn show(id: &InstanceId, window: &mut Window, cx: &mut App) {
    let texts = texts(cx);
    let store = Store::global(cx).read(cx);
    let original_name = store.instances.get(id).map(|it| it.name.clone());
    let proposed_name = (texts.common.copy_of)(&original_name.unwrap_or_default());
    let name = ui::line(proposed_name, "", window, cx);
    let parts = cx.new(|_| CopyParts::default());
    let (shown_name, shown_parts, id) = (name.clone(), parts.clone(), id.clone());
    ui::show_dialog(
        texts.common.duplicate,
        texts.common.duplicate,
        move |_, cx| {
            type Part = (&'static str, fn(&mut CopyParts) -> &mut bool);
            let all: [Part; 8] = [
                (texts.common.worlds, |it| &mut it.worlds),
                (texts.common.mods, |it| &mut it.mods),
                (texts.common.resource_packs, |it| &mut it.resource_packs),
                (texts.common.shaders, |it| &mut it.shaders),
                (texts.common.options, |it| &mut it.options),
                (texts.common.servers, |it| &mut it.servers),
                (texts.common.screenshots, |it| &mut it.screenshots),
                (texts.common.playtime, |it| &mut it.playtime),
            ];
            let mut current = *shown_parts.read(cx);
            let boxes: Vec<_> = all
                .into_iter()
                .enumerate()
                .map(|(index, (name, part))| {
                    let parts = shown_parts.clone();
                    Checkbox::new(("copy-part", index))
                        .label(name)
                        .checked(*part(&mut current))
                        .on_change(move |on: &bool, _, cx| {
                            parts.update(cx, |parts, cx| {
                                *part(parts) = *on;
                                cx.notify();
                            });
                        })
                })
                .collect();
            div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .child(widgets::field(texts.common.name, Input::new(&shown_name)))
                .child(widgets::subtitle(texts.instance.copied_along).pt(px(6.)))
                .children(boxes)
                .into_any_element()
        },
        move |_, cx| {
            let Some(name) = ui::typed(&name, cx) else {
                return false;
            };
            let parts = *parts.read(cx);
            Store::global(cx).update(cx, |store, cx| store.duplicate(&id, name, parts, cx));
            true
        },
        window,
        cx,
    );
}
