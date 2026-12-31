//! A dialog that gives resource packs and shaders to other instances.

use std::collections::HashSet;

use forb_core::{Instance, InstanceId};
use gpui_kit::{
    component::{Disableable, checkbox::Checkbox},
    prelude::FluentBuilder,
    *,
};

use crate::{store::Store, texts::texts, ui, widgets};

/// The other instances, and what the player chose.
struct Others {
    instances: Vec<Instance>,
    /// Those that have everything already, once that's known.
    having: Option<HashSet<InstanceId>>,
    chosen: HashSet<InstanceId>,
    _looking: Task<()>,
}

/// Asks which instances get the packs at `paths` of the instance `id`.
pub(crate) fn ask(id: &InstanceId, paths: Vec<String>, window: &mut Window, cx: &mut App) {
    let texts = texts(cx);
    let store = Store::global(cx).read(cx);
    let others = store.sorted().into_iter().filter(|it| it.id != *id);
    let instances: Vec<_> = others.cloned().collect();
    let look = {
        let ids: Vec<_> = instances.iter().map(|it| it.id.clone()).collect();
        let (forb, id, paths) = (store.forb.clone(), id.clone(), paths.clone());
        async move { forb.instances_with(&id, &paths, &ids).await }
    };
    let others = cx.new(|cx| Others {
        instances,
        having: None,
        chosen: HashSet::new(),
        _looking: ui::run(cx, look, |this: &mut Others, found, cx| match found {
            Ok(found) => {
                this.having = Some(found.into_iter().collect());
                cx.notify();
            }
            Err(error) => ui::show_problem(error, cx),
        }),
    });

    let (needed, shown, id) = (others.clone(), others.clone(), id.clone());
    ui::show_dialog_if(
        texts.give_packs,
        texts.add,
        move |cx| !needed.read(cx).chosen.is_empty(),
        move |window, cx| {
            let height = ui::dialog_height(window);
            div()
                .id("other-instances")
                .max_h(height)
                .overflow_y_scroll()
                .children(rows(&shown, cx))
                .into_any_element()
        },
        move |_, cx| {
            let chosen: Vec<_> = others.read(cx).chosen.iter().cloned().collect();
            if chosen.is_empty() {
                return false;
            }
            let (id, paths) = (id.clone(), paths.clone());
            ui::run_command_and_say(
                texts.gave_packs,
                move |forb| async move { forb.give_packs(&id, &paths, &chosen).await },
                cx,
            );
            true
        },
        window,
        cx,
    );
}

/// The other instances, with a checkbox for each.
fn rows(others: &Entity<Others>, cx: &App) -> Vec<AnyElement> {
    let texts = texts(cx);
    let it = others.read(cx);
    if it.instances.is_empty() {
        return vec![widgets::hint(texts.no_other_instances, cx).into_any_element()];
    }
    let rows = it.instances.iter().enumerate().map(|(index, instance)| {
        let has = it
            .having
            .as_ref()
            .is_some_and(|it| it.contains(&instance.id));
        let is_chosen = it.chosen.contains(&instance.id);
        let is_fixed = has || it.having.is_none();
        let choose = {
            let (others, id) = (others.clone(), instance.id.clone());
            move |on: bool, cx: &mut App| {
                others.update(cx, |it, cx| {
                    if on {
                        it.chosen.insert(id.clone());
                    } else {
                        it.chosen.remove(&id);
                    }
                    cx.notify();
                });
            }
        };
        let clicked = choose.clone();
        let check = Checkbox::new(("give-to", index))
            .checked(has || is_chosen)
            .disabled(is_fixed)
            .accessibility_label(instance.name.clone())
            .on_change(move |on: &bool, _, cx| choose(*on, cx));
        let about = if has {
            texts.has_packs.to_owned()
        } else {
            widgets::version(instance)
        };
        // Hitting the box alone would need too much aiming.
        let name = widgets::row(cx)
            .id(("give-to-name", index))
            .flex_1()
            .min_w_0()
            .gap(px(12.))
            .when(!is_fixed, |it| {
                it.cursor_pointer()
                    .on_click(move |_, _, cx| clicked(!is_chosen, cx))
            })
            .child(widgets::instance_tile(instance, px(32.), cx))
            .child(widgets::two_lines(instance.name.clone(), about, cx));
        widgets::row(cx)
            .py(px(6.))
            .gap(px(12.))
            .child(check)
            .child(name)
            .into_any_element()
    });
    rows.collect()
}
