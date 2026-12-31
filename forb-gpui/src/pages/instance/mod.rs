//! The page of one instance.

pub(crate) mod bad_mod;
mod form;
pub(crate) mod log;
pub(crate) mod menus;
mod notices;
pub(crate) mod panel;
pub(crate) mod session;
mod sign;

use std::collections::HashMap;

use forb_core::{Blocked, Instance, InstanceId, Panel, Panels, PlayState, Preset, ProjectKind};
use gpui_kit::{base::LogicalStyledExt, *};

use crate::{
    browser::Browser, sections::Sections, store::Store, texts::texts, theme::look, widgets,
    window::tabs::BELOW_BUTTONS,
};
use form::Form;
use panel::{PanelView, Space};

/// The least height of panels next to each other.
const LEAST_PANEL: Pixels = px(300.);
/// The height of panels below each other.
const PANEL: Pixels = px(344.);
/// How much wider the first panel is than the others.
const FIRST: f32 = 616. / 302.;

/// What fills the tab instead of the window and its panels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Large {
    Panel(Panel),
    /// The browser, for the panel that shows what the player adds there.
    Browse(ProjectKind, Panel),
    Settings,
}

/// One instance behind its window, with Play and what is in it.
pub(crate) struct InstancePage {
    store: Entity<Store>,
    id: InstanceId,
    large: Option<Large>,
    /// What filled the tab before the browser.
    before: Option<Large>,
    /// What's in each panel, made on the first look.
    views: HashMap<Panel, PanelView>,
    browser: Option<Entity<Browser>>,
    presets: Vec<Preset>,
    form: Option<Form>,
    /// The sections of the settings.
    sections: Sections,
    /// What the sandbox blocked when the store changed last.
    blocked: Vec<Blocked>,
    _reading: Task<()>,
    _changed: Subscription,
}

impl InstancePage {
    /// Creates the page.
    pub(crate) fn new(
        store: &Entity<Store>,
        id: InstanceId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let changed = cx.observe_in(store, window, |this, _, window, cx| {
            this.look_at_blocked(window, cx);
            cx.notify();
        });
        let mut page = Self {
            store: store.clone(),
            id,
            large: None,
            before: None,
            views: HashMap::new(),
            browser: None,
            presets: Vec::new(),
            form: None,
            sections: Sections::default(),
            blocked: Vec::new(),
            _reading: Task::ready(()),
            _changed: changed,
        };
        page.look_at_blocked(window, cx);
        page
    }

    /// Reads the settings again if the sandbox blocked something new.
    fn look_at_blocked(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let instance = self.store.read(cx).instances.get(&self.id);
        let blocked = instance.map(|it| it.blocked.clone()).unwrap_or_default();
        if blocked != self.blocked {
            self.blocked = blocked;
            // Allowing something changes the settings.
            if self.large == Some(Large::Settings) {
                self.read_settings(window, cx);
            }
        }
    }

    /// Fills the tab with something, or shows the window and its panels again.
    pub(crate) fn open_large(
        &mut self,
        large: Option<Large>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.save_name(cx);
        self.before = match large {
            Some(Large::Browse(..)) => self.large,
            _ => None,
        };
        self.large = large;
        self.form = None;
        self.sections.go_to_top();
        match large {
            Some(Large::Settings) => self.read_settings(window, cx),
            Some(Large::Browse(kind, _)) => {
                let (store, id) = (&self.store, self.id.clone());
                let browser = self
                    .browser
                    .get_or_insert_with(|| cx.new(|cx| Browser::new(store, Some(id), window, cx)));
                browser.update(cx, |browser, cx| browser.show_kind(kind, window, cx));
            }
            Some(Large::Panel(_)) | None => {}
        }
        cx.notify();
    }

    /// Closes what fills the tab, returning false if nothing did.
    pub(crate) fn go_back(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let was_large = self.large.is_some();
        if was_large {
            self.open_large(self.before, window, cx);
        }
        was_large
    }

    /// Lets the player type what to search for, if something here can be searched.
    pub(crate) fn find(&self, window: &mut Window, cx: &mut Context<Self>) {
        match self.large {
            Some(Large::Panel(panel)) => match self.views.get(&panel) {
                Some(PanelView::Files(it)) => it.update(cx, |it, cx| it.find(window, cx)),
                Some(PanelView::Log(it)) => it.update(cx, |it, cx| it.find(window, cx)),
                Some(PanelView::Screenshots(it)) => {
                    it.update(cx, |it, cx| it.find(window, cx));
                }
                _ => {}
            },
            Some(Large::Browse(..)) => {
                if let Some(browser) = &self.browser {
                    browser.update(cx, |it, cx| it.find(window, cx));
                }
            }
            Some(Large::Settings) | None => {}
        }
    }

    /// Starts the game, but never stops it.
    pub(crate) fn play(&self, cx: &mut Context<Self>) {
        self.store.update(cx, |store, cx| {
            if store.play_state(&self.id) == PlayState::Ready {
                store.play_or_stop(&self.id, cx);
            }
        });
    }

    /// The panels that the player chose.
    fn panels(&self, cx: &App) -> Panels {
        let instance = self.store.read(cx).instances.get(&self.id);
        instance.map(|it| it.panels).unwrap_or_default()
    }

    /// One thing in the whole tab, with a way back.
    fn large(
        &mut self,
        large: Large,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let heading = |text: &'static str, cx: &App| {
            widgets::row(cx)
                .flex_1()
                .min_w_0()
                .child(widgets::heading(17., text))
        };
        match large {
            Large::Panel(panel) => self.large_panel(panel, window, cx),
            Large::Browse(..) => {
                let browser = self.browser.clone();
                let header = heading(texts(cx).common.browse_online, cx);
                self.large_card(header, div().size_full().children(browser), cx)
            }
            Large::Settings => {
                let body = self.settings(window, cx).into_any_element();
                self.large_card(heading(texts(cx).instance.instance_options, cx), body, cx)
            }
        }
    }

    /// The window with its sign, and the panels.
    fn small(
        &mut self,
        instance: &Instance,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let is_wide = widgets::is_wide_for_text(window);
        let notices = self.notices(cx);
        let (over, below) = if is_wide {
            (notices, Vec::new())
        } else {
            (Vec::new(), notices)
        };
        let panels: Vec<_> = self
            .panels(cx)
            .all()
            .into_iter()
            .enumerate()
            .map(|(place, panel)| {
                let space = if place == 0 || !is_wide {
                    Space::Wide
                } else {
                    Space::Narrow
                };
                let panel = self.small_panel(place, panel, space, window, cx);
                if !is_wide {
                    return panel.flex_none().h(PANEL);
                }
                let share = if place == 0 { FIRST } else { 1. };
                panel.h_full().min_w_0().flex_basis(px(0.)).flex_grow(share)
            })
            .collect();
        let panels = div().flex().gap(widgets::GAP).children(panels);
        let panels = if is_wide {
            panels.flex_row_dir(cx).flex_1().min_h(LEAST_PANEL)
        } else {
            panels.flex_col().flex_none()
        };
        let below = (!below.is_empty()).then(|| {
            div()
                .flex_none()
                .flex()
                .flex_col()
                .gap(px(8.))
                .children(below)
        });
        div()
            .id("instance-page")
            .absolute()
            .inset_0()
            // The light of a running instance reaches up to the buttons of the top bar.
            .top(-BELOW_BUTTONS)
            .pt(BELOW_BUTTONS)
            .overflow_y_scroll()
            .px(widgets::MARGIN)
            .pb(px(16.))
            .flex()
            .flex_col()
            .gap(widgets::GAP)
            .child(self.window(instance, over, window, cx))
            .children(below)
            .child(panels)
    }
}

impl Render for InstancePage {
    /// Draws the instance, or nothing once it's gone.
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(instance) = self.store.read(cx).instances.get(&self.id).cloned() else {
            return div().into_any_element();
        };
        let page = match self.large {
            Some(large) => div()
                .size_full()
                .px(widgets::MARGIN)
                .pb(px(16.))
                .child(self.large(large, window, cx))
                .into_any_element(),
            None => self.small(&instance, window, cx).into_any_element(),
        };
        let dropped = self.id.clone();
        div()
            .id("instance")
            .size_full()
            .drag_over::<ExternalPaths>(|it, _, _, cx| it.bg(look(cx).selected))
            .on_drop(cx.listener(move |this, files: &ExternalPaths, _, cx| {
                cx.stop_propagation();
                let (id, paths) = (dropped.clone(), files.paths().to_vec());
                this.store
                    .update(cx, |store, cx| store.add_files(&id, paths, cx));
            }))
            .child(page)
            .into_any_element()
    }
}
