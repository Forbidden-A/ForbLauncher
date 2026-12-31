//! The part of New instance that copies instances from other launchers.

use forb_core::{ImportProblem, ImportableInstance, OtherLauncher};
use gpui_kit::{
    component::{
        ActiveTheme,
        button::{Button, ButtonVariants},
        spinner::Spinner,
    },
    *,
};

use crate::{
    full_text::full_text,
    store::{Import, Page, Store, import_key},
    texts::texts,
    theme::{look, text_size},
    ui,
    ui::on_store,
    widgets,
};

/// Every instance of other launchers, with a button to copy it.
pub(super) fn import(store: &Store, cx: &App) -> Div {
    let texts = texts(cx);
    let launchers = OtherLauncher::ALL.into_iter().enumerate();
    let groups = launchers.filter_map(|(index, it)| group(index, it, store, cx));
    div()
        .flex()
        .flex_col()
        .gap(px(16.))
        .child(widgets::quiet(
            if store.importing.importable.is_empty() {
                texts.common.nothing_to_import
            } else {
                texts.new_instance.import_hint
            },
            cx,
        ))
        .child(div().flex().flex_col().gap(px(28.)).children(groups))
}

/// The instances of one launcher, or `None` if it has none.
fn group(index: usize, launcher: OtherLauncher, store: &Store, cx: &App) -> Option<Div> {
    let instances: Vec<_> = store
        .importing
        .importable
        .iter()
        .enumerate()
        .filter(|(_, it)| it.launcher == launcher)
        .collect();
    if instances.is_empty() {
        return None;
    }

    let importable = instances.iter().filter(|(_, it)| store.can_import(it));
    let ready = importable.count();
    let name = if ready == instances.len() {
        texts(cx).new_instance.import_all.into()
    } else {
        (texts(cx).new_instance.import_some)(ready)
    };
    let all = Button::new(("import-all", index))
        .primary()
        .label(name)
        .on_click(on_store(move |store, cx| store.import_all(launcher, cx)));
    let header = widgets::row(cx)
        .h(px(36.))
        .gap(px(8.))
        .child(widgets::subtitle(launcher.to_string()))
        .child(widgets::note(instances.len().to_string(), cx))
        .child(div().flex_1())
        .children((ready > 0).then_some(all));
    let rows = instances
        .into_iter()
        .map(|(index, it)| row(index, it, store, cx));
    Some(div().child(header).children(rows))
}

/// One instance, with a button or how far its import is.
fn row(index: usize, instance: &ImportableInstance, store: &Store, cx: &App) -> impl IntoElement {
    let texts = texts(cx);
    let key = import_key(instance);
    let state = store.importing.imports.get(&key);
    let problem = match (&instance.problem, state) {
        (Some(ImportProblem::Loader(loader)), _) => Some((texts.common.import_no_loader)(loader)),
        (Some(ImportProblem::OwnPart(part)), _) => Some((texts.new_instance.import_own_part)(part)),
        (Some(ImportProblem::Unreadable), _) => Some(texts.new_instance.import_unreadable.into()),
        (None, Some(Import::Failed(error))) => Some(texts.error(error)),
        (None, _) => None,
    };
    let failed = matches!(state, Some(Import::Failed(_)));

    let button = Button::new(("import", index))
        .on_click(on_store(move |store, cx| store.import(key.clone(), cx)));
    let action = match state {
        _ if instance.problem.is_some() => None,
        Some(Import::Done(id)) if store.instances.get(id).is_some() => {
            let page = Page::Instance(id.clone());
            let open = Button::new(("open-import", index))
                .ghost()
                .label(texts.common.open)
                .on_click(ui::open(page));
            Some(open.into_any_element())
        }
        None | Some(Import::Done(_)) => Some(button.label(texts.common.import).into_any_element()),
        Some(Import::Failed(_)) => Some(button.label(texts.common.try_again).into_any_element()),
        Some(Import::Waiting) => {
            Some(widgets::note(texts.new_instance.import_waiting, cx).into_any_element())
        }
        Some(Import::Running(_)) => {
            let fraction = store
                .tasks
                .preparing(&instance.version_id)
                .and_then(|task| task.fraction());
            let text = match fraction {
                Some(fraction) if fraction < 1. => texts.share(fraction),
                _ => texts.new_instance.import_copying.into(),
            };
            let running = widgets::row(cx)
                .gap(px(8.))
                .child(Spinner::new())
                .child(text);
            Some(running.into_any_element())
        }
    };

    let version = texts.version_line(&instance.version_id, instance.loader.as_ref());
    widgets::row(cx)
        .min_h(px(60.))
        .gap(px(16.))
        .py(px(10.))
        .border_b_1()
        .border_color(look(cx).hairline)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .truncate()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(full_text(instance.name.clone())),
                )
                .child(widgets::note(version, cx))
                .children(problem.map(|problem| {
                    let color = if failed {
                        look(cx).coral
                    } else {
                        cx.theme().muted_foreground
                    };
                    div()
                        .text_size(text_size(12.))
                        .text_color(color)
                        .child(widgets::paragraph(problem, cx))
                })),
        )
        .children(action)
}
