//! The panel with an instance's mods, resource packs or shaders.

mod groups;
mod menu;
mod mods;
mod packs;
mod updates;
mod work;

pub(crate) use mods::add_loader_button;

use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use forb_core::{FileKind, InstanceContent, InstanceId, ModView, PlayState, ProjectKind};
use gpui_kit::{
    component::{
        button::Button,
        input::{InputEvent, InputState},
    },
    *,
};

use super::instance::panel::Space;
use crate::{
    pictures,
    store::{ModUpdates, Store},
    texts::texts,
    ui, widgets,
};

/// How wide and high an icon is.
const ICON_SIDE: Pixels = px(32.);
/// How many pixels an icon has.
const ICON_SIZE: (u32, u32) = (64, 64);
/// How many mods get their icons at once.
const ICONS_AT_ONCE: usize = 16;

/// An instance's mods, resource packs or shaders.
pub(crate) struct FilesPage {
    store: Entity<Store>,
    id: InstanceId,
    kind: FileKind,
    space: Space,
    /// `None` until it was read once.
    content: Option<InstanceContent>,
    /// The mods' icons by file, where `None` is a mod without one.
    icons: HashMap<String, Option<Arc<RenderImage>>>,
    search: Entity<InputState>,
    /// What the list of mods shows.
    view: ModView,
    /// Paths in the `minecraft` folder.
    selected: HashSet<String>,
    /// Whether a game or an update was changing the instance's files.
    was_changing: bool,
    /// `Store::file_changes` when this was read last.
    file_changes: u64,
    _reading: Task<()>,
    _reading_icons: Task<()>,
    _subscriptions: [Subscription; 4],
}

impl FilesPage {
    /// Creates the panel and reads the files.
    pub(crate) fn new(
        store: &Entity<Store>,
        id: InstanceId,
        kind: FileKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(texts(cx).common.search));
        let subscriptions = [
            cx.subscribe(&search, |this, search, event, cx| {
                if matches!(event, InputEvent::Change) {
                    this.view.text = ui::text_of(&search, cx);
                    cx.notify();
                }
            }),
            cx.observe(store, |this, store, cx| {
                let store = store.read(cx);
                let updates = store.installing.updates.get(&this.id);
                let changing = store.play_state(&this.id) != PlayState::Ready
                    || updates.is_some_and(ModUpdates::installing);
                let has_changed = this.file_changes != store.file_changes;
                this.file_changes = store.file_changes;
                if has_changed || (this.was_changing && !changing) {
                    this.read(cx);
                }
                this.was_changing = changing;
                cx.notify();
            }),
            ui::on_return(window, cx, |this: &mut Self, cx| this.read(cx)),
            cx.on_release(|this, cx| {
                for icon in this.icons.drain().filter_map(|(_, it)| it) {
                    cx.drop_image(icon, None);
                }
            }),
        ];
        let mut page = Self {
            file_changes: store.read(cx).file_changes,
            store: store.clone(),
            id,
            kind,
            space: Space::Narrow,
            content: None,
            icons: HashMap::new(),
            search,
            view: ModView::default(),
            selected: HashSet::new(),
            was_changing: false,
            _reading: Task::ready(()),
            _reading_icons: Task::ready(()),
            _subscriptions: subscriptions,
        };
        page.read(cx);
        page
    }

    /// Changes how much space the panel has.
    pub(crate) fn set_space(&mut self, space: Space, window: &mut Window, cx: &mut Context<Self>) {
        if self.space != space {
            self.space = space;
            // Without the search and buttons, nobody could undo either.
            self.selected.clear();
            if space != Space::Large {
                self.view.text.clear();
                self.search
                    .update(cx, |it, cx| it.set_value("", window, cx));
            }
            cx.notify();
        }
    }

    /// Reads the instance's files again, and searches for updates if that was long ago.
    pub(crate) fn read(&mut self, cx: &mut Context<Self>) {
        self.store
            .update(cx, |store, cx| store.search_updates_if_old(&self.id, cx));
        let (forb, id) = (self.store.read(cx).forb.clone(), self.id.clone());
        let read = async move { forb.instance_content(&id).await };
        self._reading = ui::run(cx, read, |this, content, cx| match content {
            Ok(content) => {
                this.content = Some(content);
                if this.kind == FileKind::Mod {
                    this.read_icons(cx);
                }
            }
            Err(error) => ui::show_problem(error, cx),
        });
    }

    /// Gets the icons that aren't there yet.
    fn read_icons(&mut self, cx: &mut Context<Self>) {
        let (forb, id) = (self.store.read(cx).forb.clone(), self.id.clone());
        let mods = self.content.iter().flat_map(|it| &it.mods);
        let missing: Vec<_> = mods
            .filter(|it| !self.icons.contains_key(&it.file))
            .map(|it| it.file.clone())
            .collect();
        self._reading_icons = cx.spawn(async move |this, cx| {
            for files in missing.chunks(ICONS_AT_ONCE) {
                let (forb, id, files) = (forb.clone(), id.clone(), files.to_vec());
                let icons = cx
                    .background_spawn(async move {
                        // A mod that can't be read has no icon.
                        let mut icons =
                            forb.mod_icons(&id, files.clone()).await.unwrap_or_default();
                        let mut small =
                            |file: &String| pictures::small_bytes(icons.remove(file)?, ICON_SIZE);
                        let icons = files.into_iter().map(|file| (small(&file), file));
                        icons.collect::<Vec<_>>()
                    })
                    .await;
                let _ = this.update(cx, |this, cx| {
                    let icons = icons.into_iter().map(|(icon, file)| (file, icon));
                    this.icons.extend(icons);
                    cx.notify();
                });
            }
        });
    }

    /// How many files there are, once that's known.
    pub(crate) fn count(&self) -> Option<usize> {
        let content = self.content.as_ref()?;
        Some(match self.kind {
            FileKind::Shader => content.shaders.len(),
            FileKind::ResourcePack => content.resource_packs.len(),
            _ => content.mods.len(),
        })
    }

    /// The buttons that belong next to the panel's title.
    pub(crate) fn tools(&self, cx: &mut Context<Self>) -> Div {
        let tools = widgets::row(cx).flex_none().gap(px(8.));
        let Some(content) = &self.content else {
            return tools;
        };
        let updates = self.updates(cx);
        if self.space != Space::Large {
            let updates = (self.kind == FileKind::Mod)
                .then(|| self.small_update_button(content, &updates, cx))
                .flatten();
            return tools.children(updates);
        }
        let updates = if self.kind == FileKind::Mod {
            self.update_buttons(content, &updates, cx)
        } else {
            widgets::row(cx)
                .gap(px(6.))
                .children(self.undo_button(content, cx))
                .children(self.unchecked_button(content, cx))
        };
        tools.child(updates).children(self.menu(content, cx))
    }

    /// Lets the player type what to search for.
    pub(crate) fn find(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.shows_search() && self.selected.is_empty() {
            ui::focus(&self.search, window, cx);
        }
    }

    /// Whether there's space for the search, and something to find.
    fn shows_search(&self) -> bool {
        self.space == Space::Large && self.count() != Some(0)
    }

    /// Whether a search for a bad mod needs the files as they are.
    fn is_searching(&self, cx: &App) -> bool {
        let instance = self.store.read(cx).instances.get(&self.id);
        instance.is_some_and(|it| it.problem_search.is_some())
    }
}

impl Render for FilesPage {
    /// Draws the search and the files.
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page = div().size_full().flex().flex_col();
        let Some(content) = self.content.clone() else {
            return page;
        };
        let search = self.shows_search().then(|| self.search_line(cx));
        let list = if self.kind == FileKind::Mod {
            self.mods(&content, cx)
        } else {
            self.packs(&content, cx)
        };
        page.children(search).child(list)
    }
}

/// The kind of project that these files are.
pub(crate) fn project_kind(kind: FileKind) -> ProjectKind {
    match kind {
        FileKind::Shader => ProjectKind::Shader,
        FileKind::ResourcePack => ProjectKind::ResourcePack,
        FileKind::DataPack | FileKind::World => ProjectKind::DataPack,
        FileKind::Modpack => ProjectKind::Modpack,
        FileKind::Mod => ProjectKind::Mod,
    }
}

/// The rest of a panel, for a list.
fn filled() -> Div {
    div().flex_1().min_h_0().flex().flex_col()
}

/// A text in place of an empty list.
fn nothing(text: &'static str, cx: &App) -> Div {
    filled().child(widgets::quiet(text, cx).pt(px(4.)))
}

/// The player wants to look for files online.
pub(crate) struct WantsToBrowse;

impl EventEmitter<WantsToBrowse> for FilesPage {}

/// The button that opens the browser, for a panel without files.
fn browse_button(cx: &mut Context<FilesPage>) -> Div {
    let button = Button::new("browse-first")
        .label(texts(cx).common.browse_online)
        .on_click(cx.listener(|_, _, _, cx| cx.emit(WantsToBrowse)));
    widgets::row(cx).pt(px(12.)).child(button)
}

/// A square with an icon, or with the first letter of `name` on a colour of its own.
fn tile(name: &str, icon: Option<Arc<RenderImage>>, is_on: bool, cx: &App) -> Div {
    widgets::letter_tile(name, icon, ICON_SIDE, cx).opacity(if is_on { 1. } else { 0.55 })
}
