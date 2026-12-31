//! A dialog that writes an instance to a file.

use std::collections::HashSet;

use forb_core::{Export, ExportKind, ExportPart, ForbResult, InstanceId, downloads_folder};
use gpui_kit::{
    component::{
        Disableable, WindowExt,
        button::{Button, ButtonVariants},
        checkbox::Checkbox,
        input::{Input, InputState},
        spinner::Spinner,
        tooltip::Tooltip,
    },
    *,
};

use crate::{
    store::Store,
    texts::{Texts, texts},
    ui, widgets,
};

struct ExportDialog {
    id: InstanceId,
    kind: ExportKind,
    name: Entity<InputState>,
    version: Entity<InputState>,
    summary: Entity<InputState>,
    parts: Option<ForbResult<Vec<ExportPart>>>,
    chosen: HashSet<String>,
    /// Whether the player wrote something about the instance.
    has_notes: bool,
    with_notes: bool,
    _loading: Task<()>,
}

/// Shows the dialog for an instance.
pub(crate) fn show(id: &InstanceId, window: &mut Window, cx: &mut App) {
    let store = Store::global(cx).read(cx);
    let Some(instance) = store.instances.get(id) else {
        return;
    };
    let (forb, name) = (store.forb.clone(), instance.name.clone());
    let id = id.clone();
    let view = cx.new(|cx: &mut Context<ExportDialog>| {
        let parts = {
            let id = id.clone();
            async move { (forb.export_parts(&id).await, forb.notes(&id).await) }
        };
        ExportDialog {
            id,
            kind: ExportKind::Instance,
            name: ui::line(name, "", window, cx),
            version: ui::line("1.0.0", "", window, cx),
            summary: ui::line("", "", window, cx),
            parts: None,
            chosen: HashSet::new(),
            has_notes: false,
            with_notes: false,
            _loading: ui::run(cx, parts, |this, (parts, notes), _| {
                this.has_notes = notes.is_ok_and(|it| !it.trim().is_empty());
                this.parts = Some(parts);
                this.choose_usual();
            }),
        }
    });
    let title = texts(cx).common.export;
    window.open_dialog(cx, move |dialog, window, cx| {
        let height = ui::dialog_height(window);
        ui::framed(dialog, title, px(520.), cx).child(div().max_h(height).child(view.clone()))
    });
}

impl ExportDialog {
    /// Everything for a whole instance, and only what packs usually have for a pack.
    fn choose_usual(&mut self) {
        let parts = self.parts.iter().flat_map(|it| it.iter().flatten());
        let whole = self.kind == ExportKind::Instance;
        let chosen = parts.filter(|it| whole || it.is_usual);
        self.chosen = chosen.map(|it| it.name.clone()).collect();
    }

    /// Asks where the file goes, and writes it.
    fn export(&self, window: &mut Window, cx: &mut Context<Self>) {
        let store = Store::global(cx).read(cx);
        let export = Export {
            kind: self.kind,
            name: ui::text_of(&self.name, cx),
            version: ui::text_of(&self.version, cx),
            author: store.player().map(|it| it.name.clone()).unwrap_or_default(),
            summary: ui::text_of(&self.summary, cx),
            parts: self.chosen.iter().cloned().collect(),
            notes: self.with_notes,
        };
        let folder = downloads_folder().unwrap_or_default();
        let to = cx.prompt_for_new_path(&folder, Some(&export.file_name()));
        let id = self.id.clone();
        cx.spawn_in(window, async move |_, cx| {
            let Ok(Ok(Some(to))) = to.await else {
                return;
            };
            // Until then, the player can still go back to the choices.
            let _ = cx.update(|window, cx| {
                window.close_dialog(cx);
                Store::global(cx).update(cx, |store, cx| {
                    let written = to.clone();
                    store.run_command_then(
                        cx,
                        move |forb| async move { forb.export(&id, &export, &to).await },
                        move |_, (), cx| {
                            ui::say(texts(cx).common.exported, cx);
                            cx.reveal_path(&written);
                        },
                    );
                });
            });
        })
        .detach();
    }

    /// The kinds of files to choose from.
    fn kinds(&self, cx: &mut Context<Self>) -> Div {
        let texts = texts(cx);
        let kinds = ExportKind::ALL.map(|kind| {
            let name = match kind {
                ExportKind::Instance => texts.instance.export_whole,
                ExportKind::Modrinth => "Modrinth",
                ExportKind::CurseForge => "CurseForge",
            };
            (kind, name.into())
        });
        let choose = ui::on_choice(cx, |this: &mut Self, kind, _, _| {
            this.kind = kind;
            this.choose_usual();
        });
        widgets::choices("export-kind", kinds, self.kind, choose, cx)
    }

    /// The list with what can go into the file, once it's known.
    fn parts(&self, cx: &mut Context<Self>) -> AnyElement {
        let texts = texts(cx);
        match &self.parts {
            None => Spinner::new().into_any_element(),
            Some(Err(error)) => widgets::paragraph(texts.error(error), cx).into_any_element(),
            Some(Ok(parts)) => {
                let rows: Vec<_> = parts
                    .iter()
                    .enumerate()
                    .map(|(index, part)| self.part_row(index, part, cx))
                    .collect();
                div()
                    .id("export-parts")
                    .flex_1()
                    .min_h(px(80.))
                    .overflow_y_scroll()
                    .children(rows)
                    .into_any_element()
            }
        }
    }

    /// One file or folder with its checkbox and size.
    fn part_row(
        &self,
        index: usize,
        part: &ExportPart,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let texts = texts(cx);
        let name = part.name.clone();
        let file = SharedString::from(&part.name);
        let choose = Checkbox::new(("export-part", index))
            .label(name_of(&name, texts))
            .checked(self.chosen.contains(&name))
            .on_change(cx.listener(move |this, on: &bool, _, cx| {
                ui::choose_or_not(&mut this.chosen, name.clone(), *on);
                cx.notify();
            }));
        widgets::row(cx)
            .h(px(28.))
            .justify_between()
            .id(("export-row", index))
            .tooltip(move |window, cx| Tooltip::new(file.clone()).build(window, cx))
            .child(choose)
            .child(widgets::note(texts.file_size(part.size), cx))
    }
}

/// What players call a file or folder of the game, or its own name.
fn name_of(part: &str, texts: &Texts) -> SharedString {
    match part {
        "mods" => texts.common.mods,
        "saves" => texts.common.worlds,
        "resourcepacks" => texts.common.resource_packs,
        "shaderpacks" => texts.common.shaders,
        "screenshots" => texts.common.screenshots,
        "options.txt" => texts.common.options,
        "servers.dat" => texts.common.servers,
        _ => return part.to_owned().into(),
    }
    .into()
}

impl Render for ExportDialog {
    /// Draws the kinds of files, and what goes into the chosen one.
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let texts = texts(cx);
        let hint = match self.kind {
            ExportKind::Instance => texts.instance.export_whole_hint,
            ExportKind::Modrinth => texts.instance.export_modrinth_hint,
            ExportKind::CurseForge => texts.instance.export_curseforge_hint,
        };
        let is_pack = self.kind != ExportKind::Instance;
        let parts = self.parts(cx);
        let notes = (!is_pack && self.has_notes).then(|| {
            Checkbox::new("export-notes")
                .label(texts.instance.export_notes)
                .checked(self.with_notes)
                .on_change(cx.listener(|this, on: &bool, _, cx| {
                    this.with_notes = *on;
                    cx.notify();
                }))
        });
        let cancel = Button::new("cancel-export")
            .label(texts.common.cancel)
            .on_click(|_, window, cx| window.close_dialog(cx));
        let details = is_pack.then(|| {
            div()
                .flex()
                .flex_col()
                .gap(px(12.))
                .child(widgets::field(
                    texts.common.version,
                    Input::new(&self.version),
                ))
                .child(widgets::field(
                    texts.instance.summary,
                    Input::new(&self.summary),
                ))
        });

        div()
            .size_full()
            .py(px(8.))
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(self.kinds(cx))
            .child(widgets::hint(hint, cx))
            .child(widgets::field(texts.common.name, Input::new(&self.name)))
            .children(details)
            .child(parts)
            .children(notes)
            .child(
                widgets::row(cx)
                    .flex_none()
                    .justify_end()
                    .gap(px(8.))
                    .child(cancel)
                    .child(
                        Button::new("export-now")
                            .primary()
                            .label(texts.common.export)
                            .disabled(self.chosen.is_empty())
                            .on_click(cx.listener(|this, _, window, cx| this.export(window, cx))),
                    ),
            )
    }
}
