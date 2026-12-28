//! Dialogs for what Forb can't get itself, which the player downloads in a browser.

use std::{collections::HashSet, path::PathBuf, time::Duration};

use forb_core::{FileKind, ForbResult, InstanceId, NewDownload, ProjectKind, curseforge_search};
use gpui_kit::{
    component::{Disableable, Sizable, button::Button, spinner::Spinner},
    *,
};

use crate::{
    full_text::full_text,
    store::{NewFrom, Store},
    texts::texts,
    theme::{look, text_size},
    ui, widgets,
};

/// How often Forb looks for new files.
const PAUSE: Duration = Duration::from_secs(1);

struct FromWebsite {
    id: InstanceId,
    /// The address of a search for what the player wanted.
    search: String,
    /// What arrived so far, or why Forb can't look.
    found: ForbResult<Vec<NewDownload>>,
    added: HashSet<PathBuf>,
    /// Dropping it stops the search for new files.
    _looking: Task<()>,
}

/// Offers files for an instance once a browser downloaded them.
pub(crate) fn show(
    id: InstanceId,
    kind: ProjectKind,
    text: &str,
    window: &mut Window,
    cx: &mut App,
) {
    let store = Store::global(cx).read(cx);
    let version_id = store.instances.get(&id).map(|it| it.version_id.clone());
    let search = curseforge_search(kind, text, version_id.as_deref());
    let forb = store.forb.clone();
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
            search,
            found: Ok(Vec::new()),
            added: HashSet::new(),
            _looking: looking,
        }
    });
    ui::show_view(texts(cx).from_website, px(500.), view, window, cx);
}

/// Says how to get a modpack from CurseForge.
pub(crate) fn show_for_packs(text: &str, window: &mut Window, cx: &mut App) {
    let texts = texts(cx);
    let search = curseforge_search(ProjectKind::Modpack, text, None);
    ui::show_dialog(
        texts.elsewhere,
        texts.open_import,
        move |_, cx| {
            div()
                .flex()
                .flex_col()
                .gap(px(14.))
                .text_size(text_size(13.))
                .child(widgets::paragraph(texts.packs_elsewhere, cx))
                .child(search_button(search.clone(), cx))
                .into_any_element()
        },
        |_, cx| {
            Store::global(cx).update(cx, |store, cx| {
                store.make_instance(NewFrom::Launchers, cx);
            });
            true
        },
        window,
        cx,
    );
}

fn search_button(address: String, cx: &App) -> Div {
    let button = Button::new("search-curseforge")
        .small()
        .label(texts(cx).search_curseforge)
        .on_click(move |_, _, cx| cx.open_url(&address));
    widgets::row(cx).child(button)
}

impl FromWebsite {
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

    fn row(&self, index: usize, found: &NewDownload, cx: &mut Context<Self>) -> Div {
        let texts = texts(cx);
        let name = found.path.file_name().unwrap_or_default();
        let kind = match found.kind {
            FileKind::Mod => texts.mods,
            FileKind::Modpack => texts.modpacks,
            FileKind::ResourcePack => texts.resource_packs,
            FileKind::Shader => texts.shaders,
            FileKind::DataPack => texts.data_packs,
            FileKind::World => texts.worlds,
        };
        let is_added = self.added.contains(&found.path);
        let path = found.path.clone();
        let add = Button::new(("add-download", index))
            .small()
            .label(if is_added { texts.added } else { texts.add })
            .disabled(is_added)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.added.insert(path.clone());
                let (id, path) = (this.id.clone(), path.clone());
                Store::global(cx).update(cx, |store, cx| store.add_files(&id, vec![path], cx));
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
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let texts = texts(cx);
        let page = div()
            .py(px(8.))
            .flex()
            .flex_col()
            .gap(px(14.))
            .text_size(text_size(13.));
        let search = search_button(self.search.clone(), cx);
        let found = match &self.found {
            Ok(found) => found.clone(),
            Err(_) => {
                return page
                    .child(widgets::paragraph(texts.no_downloads_folder, cx))
                    .child(search);
            }
        };
        let page = page
            .child(widgets::paragraph(texts.from_website_hint, cx))
            .child(search);
        if found.is_empty() {
            let waiting = widgets::row(cx)
                .gap(px(8.))
                .child(Spinner::new().small())
                .child(widgets::note(texts.from_website_waiting, cx));
            return page.child(waiting);
        }

        let rows: Vec<_> = found
            .iter()
            .enumerate()
            .map(|(index, it)| self.row(index, it, cx))
            .collect();
        let trust = widgets::hint(texts.from_website_trust, cx);
        let rows = div()
            .id("downloads")
            .max_h(px(260.))
            .overflow_y_scroll()
            .children(rows);
        page.child(rows).child(trust)
    }
}
