//! The page with the updates of all instances.

use forb_core::Instance;
use gpui_kit::{
    component::{Sizable, button::Button},
    *,
};

use crate::{
    full_text::full_text,
    store::{ModUpdates, SearchedBy, Store},
    texts::texts,
    theme::look,
    ui::on_store,
    updates, widgets,
};

/// The updates of every instance with mods.
pub(crate) fn all_updates(store: &Store, cx: &App) -> impl IntoElement {
    let texts = texts(cx);
    let modded: Vec<_> = store
        .instances
        .instances
        .iter()
        .filter(|it| it.loader.is_some())
        .collect();
    let is_searching = modded.iter().any(|instance| {
        store
            .installing
            .updates
            .get(&instance.id)
            .is_some_and(ModUpdates::searching)
    });
    let count = |it: &&&Instance| {
        let found = store.found_updates(&it.id);
        found.is_some_and(|it| !it.updates.is_empty())
    };
    let outdated = modded.iter().filter(count).count();
    let empty = modded
        .is_empty()
        .then(|| widgets::quiet(texts.files.no_modded, cx));
    let search = Button::new("search-everywhere")
        .label(texts.files.search_updates)
        .loading(is_searching)
        .on_click(on_store(|store, cx| {
            let modded: Vec<_> = store
                .instances
                .instances
                .iter()
                .filter(|it| it.loader.is_some())
                .map(|it| it.id.clone())
                .collect();
            for id in modded {
                store.search_updates(&id, SearchedBy::Player, cx);
            }
        }));
    let update = (outdated > 1).then(|| {
        let button = Button::new("update-everywhere")
            .label(texts.files.update_everywhere)
            .on_click(on_store(|store, cx| {
                let instances = store.instances.instances.iter();
                let found: Vec<_> = instances
                    .filter(|it| it.loader.is_some())
                    .filter_map(|instance| {
                        let updates = store.found_updates(&instance.id)?.updates.clone();
                        (!updates.is_empty()).then(|| (instance.id.clone(), updates))
                    })
                    .collect();
                for (id, updates) in found {
                    store.install_updates(&id, updates, cx);
                }
            }));
        widgets::main_button(button, cx)
    });
    let rows = modded
        .iter()
        .enumerate()
        .map(|(index, instance)| row(index, instance, store, cx));

    let header = widgets::header(texts.common.all_updates, cx)
        .child(widgets::header_button(search, cx))
        .children(update);
    let body = div().children(empty).children(rows);
    widgets::page(
        "all-updates",
        header,
        widgets::narrow(px(760.), body, cx),
        cx,
    )
}

/// One instance, with how many updates it has.
fn row(index: usize, instance: &Instance, store: &Store, cx: &App) -> impl IntoElement {
    let texts = texts(cx);
    let updates = store.installing.updates.get(&instance.id);
    let found = store.found_updates(&instance.id);
    let count = found.map(|it| it.updates.len());
    let is_installing = updates.is_some_and(ModUpdates::installing);
    let state = match count {
        _ if is_installing => match store.update_fraction(&instance.id) {
            Some(fraction) => (texts.common.installing)((fraction * 100.) as u32),
            None => texts.common.starting.into(),
        },
        _ if updates.is_some_and(ModUpdates::searching) => texts.common.searching.into(),
        None => texts.files.not_searched.into(),
        Some(0) => texts.files.up_to_date.into(),
        Some(count) => (texts.files.update_mods)(count),
    };
    let id = instance.id.clone();
    let choose = count.filter(|it| *it > 0 && !is_installing).map(|_| {
        Button::new(("choose-updates", index))
            .small()
            .label(texts.files.look_at)
            .on_click(move |_, window, cx| {
                let store = Store::global(cx).read(cx);
                let found = store.found_updates(&id).map(|it| it.updates.clone());
                if let Some(found) = found {
                    updates::show(&id, found, window, cx);
                }
            })
    });
    widgets::row(cx)
        .gap(px(14.))
        .py(px(10.))
        .border_b_1()
        .border_color(look(cx).hairline)
        .child(widgets::instance_tile(instance, px(36.), cx))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(div().truncate().child(full_text(instance.name.clone())))
                .child(widgets::note(state, cx)),
        )
        .children(choose)
}
