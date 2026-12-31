//! Dialogs for what Forb can't get itself, which the player downloads in a browser.

use std::{collections::HashSet, path::PathBuf, time::Duration};

use forb_core::{FileKind, ForbResult, InstanceId, NewDownload, ProjectKind, curseforge_search};
use gpui_kit::{
    component::{Disableable, Sizable, button::Button, spinner::Spinner},
    *,
};

use crate::{
    full_text::full_text,
    store::Store,
    texts::texts,
    theme::{look, text_size},
    ui, widgets,
};

/// How often Forb looks for new files.
const PAUSE: Duration = Duration::from_secs(1);

/// The dialog with what the player downloaded.
struct FromWebsite {
    id: InstanceId,
    /// What arrived so far, or why Forb can't look.
    found: ForbResult<Vec<NewDownload>>,
    /// What's being copied into the instance.
    adding: HashSet<PathBuf>,
    added: HashSet<PathBuf>,
    /// Dropping it stops the search for new files.
    _looking: Task<()>,
}

/// Offers files for an instance once a browser downloaded them.
pub(crate) fn show(id: InstanceId, window: &mut Window, cx: &mut App) {
    show_with(texts(cx).common.from_website, id, window, cx);
}

/// Opens a search on CurseForge's website, and offers what's downloaded there if it's for an
/// instance.
pub(crate) fn open_curseforge(
    id: Option<InstanceId>,
    kind: ProjectKind,
    text: &str,
    window: &mut Window,
    cx: &mut App,
) {
    let instances = &Store::global(cx).read(cx).instances;
    let instance = id.as_ref().and_then(|it| instances.get(it));
    let version_id = instance.map(|it| it.version_id.as_str());
    cx.open_url(&curseforge_search(kind, text, version_id));
    if let Some(id) = id {
        show_with(texts(cx).common.blocked_downloads, id, window, cx);
    }
}

/// Shows the dialog, and looks for new files until it's closed.
fn show_with(title: &'static str, id: InstanceId, window: &mut Window, cx: &mut App) {
    let forb = Store::forb(cx);
    let view = cx.new(|cx: &mut Context<FromWebsite>| {
        let looking = cx.spawn(async move |this, cx| {
            let start = cx.background_spawn(async move { forb.new_downloads().await });
            let downloads = match start.await {
                Ok(downloads) => downloads,
                Err(error) => {
                    let _ = this.update(cx, |this, cx| this.show(Err(error), cx));
                    return;
                }
            };
            loop {
                cx.background_executor().timer(PAUSE).await;
                let downloads = downloads.clone();
                let found = cx
                    .background_spawn(async move { downloads.look().await })
                    .await;
                if this.update(cx, |this, cx| this.show(found, cx)).is_err() {
                    return;
                }
            }
        });
        FromWebsite {
            id,
            found: Ok(Vec::new()),
            adding: HashSet::new(),
            added: HashSet::new(),
            _looking: looking,
        }
    });
    ui::show_view(title, px(500.), view, window, cx);
}

impl FromWebsite {
    /// Shows what was found, if that's something else than before.
    fn show(&mut self, found: ForbResult<Vec<NewDownload>>, cx: &mut Context<Self>) {
        let is_same = match (&self.found, &found) {
            (Ok(old), Ok(new)) => old == new,
            _ => false,
        };
        if !is_same {
            self.found = found;
            cx.notify();
        }
    }

    /// One new file, with a button that adds it.
    fn row(&self, index: usize, found: &NewDownload, cx: &mut Context<Self>) -> Div {
        let texts = texts(cx);
        let name = found.path.file_name().unwrap_or_default();
        let kind = match found.kind {
            FileKind::Mod => texts.common.mods,
            FileKind::Modpack => texts.common.modpacks,
            FileKind::ResourcePack => texts.common.resource_packs,
            FileKind::Shader => texts.common.shaders,
            FileKind::DataPack => texts.common.data_packs,
            FileKind::World => texts.common.worlds,
        };
        let is_added = self.added.contains(&found.path);
        let path = found.path.clone();
        let add = Button::new(("add-download", index))
            .small()
            .label(if is_added {
                texts.browser.added
            } else {
                texts.common.add
            })
            .loading(self.adding.contains(&found.path))
            .disabled(is_added)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.adding.insert(path.clone());
                let (id, paths) = (this.id.clone(), vec![path.clone()]);
                let (view, path) = (cx.weak_entity(), path.clone());
                let then = move |worked, cx: &mut App| {
                    let _ = view.update(cx, |this, cx| {
                        this.adding.remove(&path);
                        if worked {
                            this.added.insert(path);
                        }
                        cx.notify();
                    });
                };
                Store::global(cx).update(cx, |store, cx| store.add_files_and(&id, paths, then, cx));
                cx.notify();
            }));
        widgets::row(cx)
            .gap(px(12.))
            .py(px(8.))
            .border_b_1()
            .border_color(look(cx).hairline)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .child(full_text(name.to_string_lossy().into_owned())),
                    )
                    .child(widgets::note(kind, cx)),
            )
            .child(add)
    }
}

impl Render for FromWebsite {
    /// Draws the files that arrived.
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let texts = texts(cx);
        let page = div()
            .py(px(8.))
            .flex()
            .flex_col()
            .gap(px(14.))
            .text_size(text_size(13.));
        let found = match &self.found {
            Ok(found) => found.clone(),
            Err(_) => {
                return page.child(widgets::paragraph(texts.browser.no_downloads_folder, cx));
            }
        };
        let page = page.child(widgets::paragraph(texts.browser.from_website_hint, cx));
        if found.is_empty() {
            let waiting = widgets::row(cx)
                .gap(px(8.))
                .child(Spinner::new().small())
                .child(widgets::note(texts.browser.from_website_waiting, cx));
            return page.child(waiting);
        }

        let rows: Vec<_> = found
            .iter()
            .enumerate()
            .map(|(index, it)| self.row(index, it, cx))
            .collect();
        let trust = widgets::hint(texts.browser.from_website_trust, cx);
        let rows = div()
            .id("downloads")
            .max_h(px(260.))
            .overflow_y_scroll()
            .children(rows);
        page.child(rows).child(trust)
    }
}
