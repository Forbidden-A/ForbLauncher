//! The panel with an instance's worlds or servers.

mod server;
mod world;

use std::{collections::HashMap, path::PathBuf, sync::Arc};

use forb_core::{ForbResult, InstanceContent, InstanceId, Server, ServerStatus, World};
use gpui_kit::*;

use crate::{pages::instance::panel::Space, pictures, store::Store, texts::texts, ui, widgets};
use server::edit_server;

const ICON_SIDE: Pixels = px(38.);
const ICON_SIZE: (u32, u32) = (128, 128);

/// What a page has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Shows {
    Worlds,
    Servers,
}

/// An instance's worlds, or its servers.
pub(crate) struct PlacesPage {
    store: Entity<Store>,
    id: InstanceId,
    shows: Shows,
    space: Space,
    worlds: Vec<World>,
    /// Whether the version of Minecraft can start in a world.
    starts_in_worlds: bool,
    servers: Vec<Server>,
    was_read: bool,
    /// By address, or `None` while a server is being asked.
    statuses: HashMap<String, Option<ForbResult<ServerStatus>>>,
    /// By path for worlds, and by address for servers.
    icons: HashMap<String, Arc<RenderImage>>,
    file_changes: u64,
    _reading: Task<()>,
    _subscriptions: [Subscription; 3],
}

impl PlacesPage {
    /// Creates the panel and reads what it shows.
    pub(crate) fn new(
        store: &Entity<Store>,
        id: InstanceId,
        shows: Shows,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let subscriptions = [
            cx.observe(store, |this, store, cx| {
                let changes = store.read(cx).file_changes;
                if this.file_changes != changes {
                    this.file_changes = changes;
                    this.read(cx);
                }
                cx.notify();
            }),
            cx.observe_window_activation(window, |this, window, cx| {
                if window.is_window_active() {
                    this.read(cx);
                }
            }),
            cx.on_release(|this: &mut Self, cx| {
                for (_, icon) in this.icons.drain() {
                    cx.drop_image(icon, None);
                }
            }),
        ];
        let mut page = Self {
            file_changes: store.read(cx).file_changes,
            store: store.clone(),
            id,
            shows,
            space: Space::Narrow,
            worlds: Vec::new(),
            starts_in_worlds: false,
            servers: Vec::new(),
            was_read: false,
            statuses: HashMap::new(),
            icons: HashMap::new(),
            _reading: Task::ready(()),
            _subscriptions: subscriptions,
        };
        page.read(cx);
        page
    }

    /// Reads the worlds or servers again.
    pub(crate) fn read(&mut self, cx: &mut Context<Self>) {
        let (forb, id) = (self.store.read(cx).forb.clone(), self.id.clone());
        let shows = self.shows;
        let read = async move {
            if shows == Shows::Servers {
                return ForbResult::Ok((InstanceContent::default(), forb.servers(&id).await?));
            }
            Ok((forb.instance_content(&id).await?, Vec::new()))
        };
        self._reading = ui::run(cx, read, |this, read, cx| match read {
            Ok((content, servers)) => {
                this.load_icons(&content.worlds, &servers, cx);
                this.worlds = content.worlds;
                this.starts_in_worlds = content.starts_in_worlds;
                this.servers = servers;
                this.was_read = true;
                this.ask_new_servers(cx);
            }
            Err(error) => ui::show_problem(error, cx),
        });
    }

    /// Changes how much space the panel has.
    pub(crate) fn set_space(&mut self, space: Space, cx: &mut Context<Self>) {
        if self.space != space {
            self.space = space;
            cx.notify();
        }
    }

    /// How many there are, once that's known.
    pub(crate) fn count(&self) -> Option<usize> {
        let count = match self.shows {
            Shows::Worlds => self.worlds.len(),
            Shows::Servers => self.servers.len(),
        };
        self.was_read.then_some(count)
    }

    /// Adds a world from a file, or a server.
    pub(crate) fn add(view: &Entity<Self>, window: &mut Window, cx: &mut App) {
        let (id, shows) = {
            let page = view.read(cx);
            (page.id.clone(), page.shows)
        };
        match shows {
            Shows::Worlds => Store::global(cx).update(cx, |store, cx| {
                store.choose_files_to_add(&id, cx);
            }),
            Shows::Servers => edit_server(view.downgrade(), None, window, cx),
        }
    }

    /// Loads the pictures of the worlds and servers.
    fn load_icons(&mut self, worlds: &[World], servers: &[Server], cx: &mut Context<Self>) {
        let worlds: Vec<PathBuf> = worlds.iter().filter_map(|it| it.icon.clone()).collect();
        let servers: Vec<_> = servers
            .iter()
            .filter_map(|it| Some((it.address.clone(), it.icon.clone()?)))
            .collect();
        let icons = async move {
            let worlds = worlds.into_iter().filter_map(|path| {
                let icon = pictures::small_file(&path, ICON_SIZE)?;
                Some((path.display().to_string(), icon))
            });
            let servers = servers.into_iter().filter_map(|(address, icon)| {
                Some((address, pictures::small_base64(&icon, ICON_SIZE)?))
            });
            worlds.chain(servers).collect::<Vec<_>>()
        };
        ui::run(cx, icons, |this, icons, cx| {
            for (key, icon) in icons {
                if let Some(old) = this.icons.insert(key, icon) {
                    cx.drop_image(old, None);
                }
            }
        })
        .detach();
    }

    /// The picture of a world or server, or its first letter.
    fn icon(&self, key: &str, name: &str, cx: &App) -> Div {
        widgets::letter_tile(name, self.icons.get(key).cloned(), ICON_SIDE, cx)
    }

    /// Whether there's space for more than the most important facts.
    fn is_roomy(&self) -> bool {
        self.space != Space::Narrow
    }
}

impl Render for PlacesPage {
    /// Draws the worlds or servers.
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let texts = texts(cx);
        let page = div().id("places").size_full().overflow_y_scroll();
        if self.count() == Some(0) {
            let text = match self.shows {
                Shows::Worlds => texts.no_worlds,
                Shows::Servers => texts.no_servers,
            };
            return page.child(widgets::quiet(text, cx).pt(px(4.)));
        }
        let rows: Vec<_> = match self.shows {
            Shows::Worlds => {
                let worlds = self.worlds.clone();
                let worlds = worlds.iter().enumerate();
                worlds
                    .map(|(index, it)| self.world(index, it, cx).into_any_element())
                    .collect()
            }
            Shows::Servers => {
                let servers = self.servers.clone();
                let servers = servers.iter().enumerate();
                servers
                    .map(|(index, it)| self.server(index, it, cx).into_any_element())
                    .collect()
            }
        };
        page.children(rows)
    }
}
