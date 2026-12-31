//! What crashed a game, and the search for the mod that causes a problem.

use forb_core::{
    BadMod, CrashReason, Forb, ForbResult, Instance, InstanceId, NamedMod, PlayState, ProblemSearch,
};
use gpui_kit::{
    component::{Disableable, Sizable, button::Button},
    *,
};

use crate::{
    dialogs,
    store::Store,
    texts::{Texts, texts},
    theme::look,
    ui::{self, on_store},
    widgets,
};

/// Buttons that can help after a crash.
pub(crate) fn remedies(
    instance: &Instance,
    reason: Option<&CrashReason>,
    texts: &Texts,
) -> Vec<Button> {
    let id = &instance.id;
    let mut buttons = Vec::new();
    if instance.problem_search.is_some() {
        // It says what to do.
        return buttons;
    }
    if reason.is_some_and(CrashReason::misses_mod) {
        let id = id.clone();
        let get = Button::new("crash-missing")
            .small()
            .label(texts.common.get_missing)
            .on_click(move |_, window, cx| dialogs::missing_mods::show(&id, window, cx));
        buttons.push(get);
    }
    let suspects = reason.into_iter().flat_map(CrashReason::suspects);
    let suspects = suspects.enumerate();
    buttons.extend(suspects.map(|(index, it)| switch_off_button(index, id, it, texts)));

    if !reason.is_some_and(CrashReason::is_certain) && instance.loader.is_some() {
        let id = id.clone();
        let search = Button::new("crash-search")
            .small()
            .label(texts.common.find_bad_mod)
            .on_click(move |_, window, cx| ask_to_search(&id, window, cx));
        buttons.push(search);
    }
    buttons
}

/// A button that switches a mod off.
fn switch_off_button(index: usize, id: &InstanceId, found: &NamedMod, texts: &Texts) -> Button {
    let (id, found) = (id.clone(), found.clone());
    Button::new(("switch-off", index))
        .small()
        .label((texts.games.switch_off_one)(&found.name))
        .on_click(move |_, window, cx| switch_off(&id, &found, window, cx))
}

/// Switches a mod off with the ones that need it, after a question about those.
fn switch_off(id: &InstanceId, found: &NamedMod, window: &mut Window, cx: &mut App) {
    let (switched, found) = (id.clone(), found.clone());
    ui::with_content(id, window, cx, move |content, window, cx| {
        let needing = match &content {
            Ok(content) => content.needing(&found.file),
            Err(_) => Vec::new(),
        };
        let names: Vec<_> = needing.iter().map(|it| it.name.clone()).collect();
        let mut files: Vec<_> = needing.iter().map(|it| it.path()).collect();
        files.push(found.path());
        let work = move |cx: &mut App| {
            let files = files.clone();
            Store::global(cx).update(cx, |store, cx| {
                store.run_fix(&switched, cx, |forb, id| async move {
                    forb.switch_files(&id, &files, false).await
                });
            });
        };
        if names.is_empty() {
            return work(cx);
        }
        let texts = texts(cx);
        ui::confirm(
            (texts.games.switch_off_question)(&found.name),
            (texts.games.switch_off_needing)(&names.join(", ")),
            texts.common.switch_off,
            ui::Risk::Harmless,
            move |_, cx| work(cx),
            window,
            cx,
        );
    });
}

/// Explains the search, then starts it.
pub(crate) fn ask_to_search(id: &InstanceId, window: &mut Window, cx: &mut App) {
    let searched = id.clone();
    ui::with_content(id, window, cx, move |content, window, cx| {
        let mods = content.iter().flat_map(|it| &it.mods);
        let count = mods.filter(|it| it.on).count();
        let texts = texts(cx);
        ui::confirm(
            texts.common.find_bad_mod,
            (texts.games.find_bad_mod_details)(count, ProblemSearch::starts_for(count)),
            texts.games.start_search,
            ui::Risk::Harmless,
            move |_, cx| {
                let id = searched.clone();
                Store::global(cx).update(cx, |store, _| store.forget_end(&id));
                ui::run_command_and_say(
                    texts.games.search_started,
                    |forb| async move { forb.start_problem_search(&id).await },
                    cx,
                );
            },
            window,
            cx,
        );
    });
}

/// Where the search in an instance is, and what to do next.
pub(crate) fn search_notice(instance: &Instance, cx: &App) -> Option<impl IntoElement + use<>> {
    let texts = texts(cx);
    let search = instance.problem_search.as_ref()?;
    let id = &instance.id;
    let is_ready = Store::global(cx).read(cx).play_state(id) == PlayState::Ready;
    let end = |name: &'static str| end_button("end-search", id, name.into(), Vec::new());

    let mut hint = None;
    let (title, buttons) = match search {
        ProblemSearch::Try {
            started,
            on,
            of,
            starts_left,
        } => {
            let mut buttons = Vec::new();
            if *started {
                hint = Some(texts.games.search_answer.to_owned());
                buttons.push(answer_button(
                    "problem-gone",
                    id,
                    texts.games.problem_gone,
                    false,
                ));
                buttons.push(answer_button(
                    "problem-there",
                    id,
                    texts.games.problem_there,
                    true,
                ));
            } else {
                hint = Some((texts.games.search_next)(*starts_left));
            }
            buttons.push(end(texts.games.stop_search));
            ((texts.games.search_on)(*on, *of), buttons)
        }
        ProblemSearch::NoMod => (
            texts.games.search_no_mod.into(),
            vec![end(texts.common.done)],
        ),
        ProblemSearch::Found(bad) => {
            let names: Vec<_> = bad.iter().map(|it| it.known_as.name.as_str()).collect();
            let title = match names.as_slice() {
                [name] => (texts.games.search_found)(name),
                names => (texts.games.search_found_together)(&names.join(", ")),
            };
            let needing: Vec<_> = bad
                .iter()
                .flat_map(|it| &it.needed_by)
                .map(String::as_str)
                .collect();
            hint = (!needing.is_empty())
                .then(|| (texts.games.switch_off_needing)(&needing.join(", ")));
            let off = |(index, bad): (usize, &BadMod)| {
                let name = (texts.games.switch_off_one)(&bad.known_as.name);
                end_button(
                    ("end-without", index),
                    id,
                    name,
                    vec![bad.known_as.file.clone()],
                )
            };
            let buttons = bad.iter().enumerate().map(off);
            (title, buttons.chain([end(texts.games.leave_on)]).collect())
        }
    };
    let hint = hint.map(|it| widgets::hint(it, cx));
    let buttons = buttons.into_iter().map(|it| it.disabled(!is_ready));
    Some(
        notice(look(cx).selected)
            .child(widgets::paragraph(title, cx).font_weight(FontWeight::SEMIBOLD))
            .children(hint)
            .child(button_line(buttons, cx)),
    )
}

/// The box around a message with several buttons below it.
pub(crate) fn notice(color: Hsla) -> Div {
    widgets::notice(color).flex_col().gap(px(6.))
}

/// Buttons below a message.
pub(crate) fn button_line(buttons: impl IntoIterator<Item = Button>, cx: &App) -> Div {
    widgets::row(cx)
        .flex_wrap()
        .pt(px(4.))
        .gap(px(8.))
        .children(buttons)
}

/// A button that answers whether the problem is still there.
fn answer_button(
    name: &'static str,
    id: &InstanceId,
    label: &'static str,
    still_there: bool,
) -> Button {
    search_button(name, id, label, move |forb, id| async move {
        forb.answer_problem_search(&id, still_there).await
    })
}

/// A button that ends the search with the mods in `off` switched off.
fn end_button(
    name: impl Into<ElementId>,
    id: &InstanceId,
    label: String,
    off: Vec<String>,
) -> Button {
    search_button(name, id, label, move |forb, id| {
        let off = off.clone();
        async move { forb.end_problem_search(&id, &off).await }
    })
}

/// A button that runs `work` for the search in an instance.
fn search_button<F>(
    name: impl Into<ElementId>,
    id: &InstanceId,
    label: impl Into<SharedString>,
    work: impl Fn(Forb, InstanceId) -> F + 'static,
) -> Button
where
    F: Future<Output = ForbResult<()>> + Send + 'static,
{
    let id = id.clone();
    Button::new(name)
        .small()
        .label(label)
        .on_click(on_store(move |store, cx| {
            store.run_fix(&id, cx, &work);
        }))
}
