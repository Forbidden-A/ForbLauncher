//! The current page, the tabs, and the way back.

use std::{mem, time::Duration};

use forb_core::{InstanceId, LastTab, LastWindow, WindowPlace};
use gpui_kit::*;

use super::Store;

/// How long the window has to stay in its place until that's saved.
const WINDOW_DELAY: Duration = Duration::from_millis(400);

/// How many pages the way back can have.
const MOST_BEFORE: usize = 50;

/// What the main panel shows.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum Page {
    Home,
    NewInstance,
    Settings,
    Accounts,
    Instance(InstanceId),
    /// The server that plays an instance's mods.
    Server(InstanceId),
    Skins,
    Screenshots,
    News,
    Playtime,
    Updates,
    /// Where to support the creators of mods.
    Support,
}

/// A tab beside the current one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Neighbor {
    Next,
    Previous,
}

/// Where a new instance comes from.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum NewFrom {
    #[default]
    Nothing,
    /// A modpack on Modrinth or CurseForge.
    Modpacks,
    /// A modpack that the player has or a link to one.
    File,
    /// Other launchers.
    Launchers,
}

impl Page {
    /// Whether it gets a tab, which only instances, servers and tasks do.
    fn has_tab(&self) -> bool {
        match self {
            Self::NewInstance | Self::Instance(_) | Self::Server(_) => true,
            Self::Home
            | Self::Settings
            | Self::Accounts
            | Self::Skins
            | Self::Screenshots
            | Self::News
            | Self::Playtime
            | Self::Updates
            | Self::Support => false,
        }
    }
}

/// Which page is shown, and the ways to others.
pub(crate) struct Navigation {
    pub(crate) page: Page,
    /// What `Page::NewInstance` shows.
    pub(crate) new_from: NewFrom,
    /// The pages that were shown before `page`, with the last one at the end.
    pub(super) before: Vec<Page>,
    /// The pages with a tab after Home's.
    pub(crate) tabs: Vec<Page>,
    /// The tabs that were closed, the last one at the end.
    pub(super) closed: Vec<Page>,
    /// The tabs of the last start that weren't opened again yet.
    pub(super) last_tabs: Vec<LastTab>,
    /// How the window looks, as it was saved last.
    pub(crate) last_window: LastWindow,
    /// A new look takes the place of the one before.
    pub(super) saving_window: Task<()>,
}

impl Navigation {
    /// Home, with the tabs of the last start waiting for their instances.
    pub(super) fn new(last_window: LastWindow) -> Self {
        Self {
            page: Page::Home,
            new_from: NewFrom::default(),
            before: Vec::new(),
            tabs: Vec::new(),
            closed: Vec::new(),
            last_tabs: last_window.tabs.clone(),
            last_window,
            saving_window: Task::ready(()),
        }
    }
}

impl Store {
    /// Shows `page`, in a tab if it's one that has one.
    pub(crate) fn open(&mut self, page: Page, cx: &mut Context<Self>) {
        if page.has_tab() {
            self.navigation.closed.retain(|it| *it != page);
            if !self.navigation.tabs.contains(&page) {
                self.navigation.tabs.push(page.clone());
            }
        }
        if self.navigation.page != page {
            // It was about the page before.
            self.problem = None;
            let before = mem::replace(&mut self.navigation.page, page);
            if self.navigation.before.len() == MOST_BEFORE {
                self.navigation.before.remove(0);
            }
            self.navigation.before.push(before);
        }
        cx.notify();
    }

    /// Shows the page that makes an instance, where it comes `from` there.
    pub(crate) fn make_instance(&mut self, from: NewFrom, cx: &mut Context<Self>) {
        self.navigation.new_from = from;
        self.open(Page::NewInstance, cx);
    }

    /// Closes the tab of `page`, or leaves it if it has none, while a game keeps running.
    pub(crate) fn close(&mut self, page: &Page, cx: &mut Context<Self>) {
        let index = self.navigation.tabs.iter().position(|tab| tab == page);
        if let Some(index) = index {
            self.navigation.tabs.remove(index);
            self.navigation.closed.push(page.clone());
        }
        if *page == Page::NewInstance {
            self.navigation.new_from = NewFrom::default();
        }
        if self.navigation.page == *page {
            let next_page = match index {
                Some(index) => self
                    .navigation
                    .tabs
                    .get(index)
                    .or(self.navigation.tabs.last()),
                None => self
                    .navigation
                    .before
                    .last()
                    .filter(|it| self.navigation.tabs.contains(it)),
            };
            self.navigation.page = next_page.cloned().unwrap_or(Page::Home);
        }
        cx.notify();
    }

    /// Shows the page from before the current one, but no tab that was closed since then.
    pub(crate) fn open_before(&mut self, cx: &mut Context<Self>) {
        while let Some(page) = self.navigation.before.pop() {
            let is_open = !page.has_tab() || self.navigation.tabs.contains(&page);
            if is_open && page != self.navigation.page {
                self.problem = None;
                self.navigation.page = page;
                cx.notify();
                return;
            }
        }
    }

    /// Opens the tab again that was closed last.
    pub(crate) fn open_closed(&mut self, cx: &mut Context<Self>) {
        while let Some(page) = self.navigation.closed.pop() {
            if self.is_known(&page) {
                self.open(page, cx);
                return;
            }
        }
    }

    /// Shows the tab at `index`, where Home is the first one, and any big number means the
    /// last one.
    pub(crate) fn show_tab(&mut self, index: usize, cx: &mut Context<Self>) {
        let page = match index.min(self.navigation.tabs.len()) {
            0 => Page::Home,
            index => self.navigation.tabs[index - 1].clone(),
        };
        self.open(page, cx);
    }

    /// Shows the tab after the current one, or the one before it, going around at the ends.
    pub(crate) fn show_neighbor(&mut self, neighbor: Neighbor, cx: &mut Context<Self>) {
        let count = self.navigation.tabs.len() + 1;
        let current_index = self
            .navigation
            .tabs
            .iter()
            .position(|it| *it == self.navigation.page);
        let current_index = current_index.map_or(0, |it| it + 1);
        let step = match neighbor {
            Neighbor::Next => 1,
            Neighbor::Previous => count - 1,
        };
        self.show_tab((current_index + step) % count, cx);
    }

    /// Whether `page` can be shown, which it can't once its instance is gone.
    fn is_known(&self, page: &Page) -> bool {
        match page {
            Page::Instance(id) | Page::Server(id) => self.instances.get(id).is_some(),
            _ => true,
        }
    }

    /// Closes the tabs of instances that are gone.
    pub(super) fn close_missing_tabs(&mut self) {
        let mut tabs = mem::take(&mut self.navigation.tabs);
        tabs.retain(|it| self.is_known(it));
        self.navigation.tabs = tabs;
        if !self.is_known(&self.navigation.page) {
            self.navigation.page = Page::Home;
        }
    }

    /// Opens the tabs of the last start again, once their instances are known.
    pub(super) fn open_last_tabs(&mut self) {
        if self.instances.instances.is_empty() {
            return;
        }
        for tab in mem::take(&mut self.navigation.last_tabs) {
            let mut instances = self.instances.instances.iter();
            let Some(instance) = instances.find(|it| it.id.to_string() == tab.instance) else {
                continue;
            };
            let id = instance.id.clone();
            let page = if tab.is_server {
                Page::Server(id)
            } else {
                Page::Instance(id)
            };
            if !self.navigation.tabs.contains(&page) {
                self.navigation.tabs.push(page);
            }
        }
    }

    /// Remembers the tabs and where the window is, for the next start.
    pub(crate) fn remember_window(&mut self, place: Option<WindowPlace>, cx: &mut Context<Self>) {
        // They would be lost before they were opened again.
        if !self.navigation.last_tabs.is_empty() {
            return;
        }
        let tab = |id: &InstanceId, is_server| LastTab {
            instance: id.to_string(),
            is_server,
        };
        let tabs = self.navigation.tabs.iter().filter_map(|page| match page {
            Page::Instance(id) => Some(tab(id, false)),
            Page::Server(id) => Some(tab(id, true)),
            _ => None,
        });
        let window = LastWindow {
            place,
            tabs: tabs.collect(),
        };
        if self.navigation.last_window == window {
            return;
        }
        self.navigation.last_window = window.clone();
        let forb = self.forb.clone();
        let timer = cx.background_executor().timer(WINDOW_DELAY);
        self.navigation.saving_window = cx.background_spawn(async move {
            timer.await;
            forb.save_last_window(&window).await;
        });
    }
}
