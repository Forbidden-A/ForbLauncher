//! The main window, which shows the current page, and the window for when Forb can't start.

use std::{collections::HashMap, path::Path, ptr};

use forb_core::{Background, Dir, ForbError, InstanceId, WindowPlace};
use gpui_kit::{
    base::LogicalStyledExt,
    component::{
        ActiveTheme, Icon, IconName, Sizable, TitleBar,
        button::{Button, ButtonVariants},
    },
    *,
};

use crate::{
    About, CloseTab, Find, GoBack, Minimize, NewInstance, NextTab, OpenClosedTab, OpenSettings,
    PageBefore, Play, PreviousTab, ShowTab, Zoom, about,
    full_text::full_text,
    load_chip::LoadChip,
    pages::{
        AccountsPage, HomePage, InstancePage, NewInstancePage, NewsPage, ScreenshotsPage,
        ServerPage, SettingsPage, SkinsPage, SupportPage, all_updates, playtime,
    },
    progress_bar::ProgressBar,
    store::{ForbUpdateState, Neighbor, Page, Store},
    tabs::{TOP_BAR, show_current, top_bar},
    texts::{Texts, texts},
    theme::{look, text_size},
    ui::{self, on_store},
    widgets,
};

/// How strong the colours of the background picture are in a tinted theme.
const TINTED_PICTURE_OPACITY: f32 = 0.3;

/// The key context of shortcuts that something in front of the page can take first, e.g., a menu.
pub(crate) const CONTEXT: &str = "Forb";

/// Everything in Forb's window.
pub(crate) struct MainWindow {
    store: Entity<Store>,
    focus: FocusHandle,
    /// Where the row of tabs is scrolled to.
    tab_scroll: ScrollHandle,
    /// The page whose tab was scrolled to last.
    last_page: Page,
    /// The texts of the language that the pages were made for.
    texts: &'static Texts,
    home: Entity<HomePage>,
    new_instance: Option<Entity<NewInstancePage>>,
    settings: Option<Entity<SettingsPage>>,
    accounts: Option<Entity<AccountsPage>>,
    skins: Option<Entity<SkinsPage>>,
    screenshots: Option<Entity<ScreenshotsPage>>,
    news: Option<Entity<NewsPage>>,
    support: Option<Entity<SupportPage>>,
    instances: HashMap<InstanceId, Entity<InstancePage>>,
    servers: HashMap<InstanceId, Entity<ServerPage>>,
    load_chip: Entity<LoadChip>,
    progress_bar: Entity<ProgressBar>,
    _subscriptions: [Subscription; 5],
}

impl MainWindow {
    /// Creates the window's content and listens to everything that changes it.
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let store = Store::global(cx);
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let store_changes = cx.observe_in(&store, window, |this, store, window, cx| {
            this.forget_closed_pages(&store, cx);
            this.remember_place(window, cx);
            if !ptr::eq(this.texts, texts(cx)) {
                this.change_language(window, cx);
            }
            let store = store.read(cx);
            if this.last_page != store.page {
                this.last_page = store.page.clone();
                show_current(&this.tab_scroll, store, cx);
                // Otherwise Return would still press the tab that was clicked.
                if !window.last_input_was_keyboard() {
                    this.focus.focus(window, cx);
                }
            }
            cx.notify();
        });
        // The player can have changed files while Forb was in the background.
        let activation = cx.observe_window_activation(window, |this, window, cx| {
            let is_active = window.is_window_active();
            this.store
                .update(cx, |store, _| store.is_in_front = is_active);
            if is_active {
                this.store.update(cx, |store, cx| {
                    store.reload_instances(cx);
                    store.reload_settings(cx);
                    store.reload_importable(cx);
                    store.look_for_screenshots(cx);
                });
            }
        });

        let system_theme = cx.observe_window_appearance(window, |this, _, cx| {
            this.store.update(cx, |store, cx| store.show_appearance(cx));
        });

        let bounds_changes = cx.observe_window_bounds(window, |this, window, cx| {
            this.remember_place(window, cx);
        });
        // Keys only work while something in the window has the focus.
        let lost_focus = cx.on_focus_lost(window, |this, window, cx| {
            this.focus.focus(window, cx);
        });

        // With an icon in the menu bar, Forb stays only there.
        window.on_window_should_close(cx, |_, cx| ui::may_close(cx));

        Self {
            load_chip: cx.new(|_| LoadChip::default()),
            progress_bar: cx.new(|cx| ProgressBar::new(&store, cx)),
            home: cx.new(|cx| HomePage::new(&store, window, cx)),
            last_page: store.read(cx).page.clone(),
            texts: texts(cx),
            tab_scroll: ScrollHandle::new(),
            store,
            focus,
            new_instance: None,
            settings: None,
            accounts: None,
            skins: None,
            screenshots: None,
            news: None,
            support: None,
            instances: HashMap::new(),
            servers: HashMap::new(),
            _subscriptions: [
                store_changes,
                activation,
                system_theme,
                bounds_changes,
                lost_focus,
            ],
        }
    }

    /// Drops the pages whose tabs were closed, and those that load anew each time they're opened.
    fn forget_closed_pages(&mut self, store: &Entity<Store>, cx: &App) {
        let store = store.read(cx);
        let tabs = &store.tabs;
        self.new_instance
            .take_if(|_| !tabs.contains(&Page::NewInstance));
        self.accounts.take_if(|_| store.page != Page::Accounts);
        self.news.take_if(|_| store.page != Page::News);
        self.support.take_if(|_| store.page != Page::Support);
        self.servers
            .retain(|id, _| tabs.contains(&Page::Server(id.clone())));
        self.instances
            .retain(|id, _| tabs.contains(&Page::Instance(id.clone())));
    }

    /// Recreates the pages whose fields still have hints in the old language.
    fn change_language(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.texts = texts(cx);
        let store = self.store.clone();
        self.home = cx.new(|cx| HomePage::new(&store, window, cx));
        self.screenshots = None;
        self.instances.clear();
        if let Some(settings) = &self.settings {
            settings.update(cx, |it, cx| it.change_language(window, cx));
        }
        // The tabs can also be in another order now.
        show_current(&self.tab_scroll, self.store.read(cx), cx);
    }

    /// Saves where the window is, for the next start.
    fn remember_place(&self, window: &Window, cx: &mut Context<Self>) {
        let bounds = window.window_bounds();
        let is_maximized = matches!(bounds, WindowBounds::Maximized(_));
        let bounds = bounds.get_bounds();
        let screen = window.display(cx).and_then(|it| it.uuid().ok());
        let place = WindowPlace {
            x: bounds.origin.x.into(),
            y: bounds.origin.y.into(),
            width: bounds.size.width.into(),
            height: bounds.size.height.into(),
            is_maximized,
            screen: screen.map(|it| it.to_string()),
        };
        self.store
            .update(cx, |store, cx| store.remember_window(Some(place), cx));
    }

    /// The current page, created when it's first shown.
    fn page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let store = &self.store;
        match store.read(cx).page.clone() {
            Page::Home => self.home.clone().into_any_element(),
            Page::Accounts => self
                .accounts
                .get_or_insert_with(|| cx.new(|cx| AccountsPage::new(store, window, cx)))
                .clone()
                .into_any_element(),
            Page::Playtime => playtime(store.read(cx), window, cx).into_any_element(),
            Page::Updates => all_updates(store.read(cx), cx).into_any_element(),
            Page::Skins => self
                .skins
                .get_or_insert_with(|| cx.new(|cx| SkinsPage::new(store, cx)))
                .clone()
                .into_any_element(),
            Page::Screenshots => self
                .screenshots
                .get_or_insert_with(|| cx.new(|cx| ScreenshotsPage::new(store, None, window, cx)))
                .clone()
                .into_any_element(),
            Page::Support => self
                .support
                .get_or_insert_with(|| cx.new(|cx| SupportPage::new(store, cx)))
                .clone()
                .into_any_element(),
            Page::News => self
                .news
                .get_or_insert_with(|| cx.new(|cx| NewsPage::new(store, cx)))
                .clone()
                .into_any_element(),
            Page::Server(id) => self
                .servers
                .entry(id.clone())
                .or_insert_with(|| cx.new(|cx| ServerPage::new(store, id, window, cx)))
                .clone()
                .into_any_element(),
            Page::NewInstance => self
                .new_instance
                .get_or_insert_with(|| cx.new(|cx| NewInstancePage::new(store, window, cx)))
                .clone()
                .into_any_element(),
            Page::Settings => self
                .settings
                .get_or_insert_with(|| cx.new(|cx| SettingsPage::new(store, window, cx)))
                .clone()
                .into_any_element(),
            Page::Instance(id) => self
                .instances
                .entry(id.clone())
                .or_insert_with(|| cx.new(|cx| InstancePage::new(store, id, window, cx)))
                .clone()
                .into_any_element(),
        }
    }

    /// What went wrong last, with a button to close it.
    fn problem(&self, cx: &App) -> Option<impl IntoElement> {
        let store = self.store.read(cx);
        let error = store.problem.as_ref()?;
        let retry = store.retry.clone().map(|retry| {
            Button::new("retry-problem")
                .primary()
                .small()
                .label(texts(cx).try_again)
                .on_click(on_store(move |store, cx| {
                    store.problem = None;
                    retry(store, cx);
                }))
        });
        Some(
            widgets::strip(look(cx).panel, cx)
                .text_size(text_size(13.))
                .child(Icon::new(IconName::TriangleAlert).text_color(look(cx).coral))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(widgets::paragraph(texts(cx).error(error), cx)),
                )
                .children(retry)
                .child(
                    Button::new("close-problem")
                        .ghost()
                        .xsmall()
                        .icon(IconName::Close)
                        .tooltip(texts(cx).close)
                        .accessibility_label(texts(cx).close)
                        .on_click(on_store(|store, cx| {
                            store.problem = None;
                            cx.notify();
                        })),
                ),
        )
    }

    /// What the player has to download in a browser, until everything arrived.
    fn blocked_downloads(&self, cx: &App) -> Option<impl IntoElement + use<>> {
        let blocked = &self.store.read(cx).blocked_downloads;
        if blocked.is_empty() {
            return None;
        }
        let texts = texts(cx);
        let rows = blocked.iter().enumerate().map(|(index, file)| {
            let done = file
                .done
                .then(|| Icon::new(IconName::Check).text_color(look(cx).green));
            let open = file.page.clone().filter(|_| !file.done).map(|page| {
                Button::new(("open-blocked", index))
                    .small()
                    .label(texts.open)
                    .accessibility_label(format!("{}: {}", texts.open, file.name))
                    .on_click(move |_, _, cx| cx.open_url(&page))
            });
            let name = full_text(file.name.clone());
            widgets::row(cx)
                .flex_none()
                .h(px(34.))
                .gap(px(10.))
                .child(div().flex_1().min_w_0().truncate().child(name))
                .children(done)
                .children(open)
        });
        let rows = div()
            .id("blocked-downloads")
            .max_h(px(180.))
            .overflow_y_scroll()
            .children(rows);
        let cancel = Button::new("cancel-blocked")
            .ghost()
            .small()
            .label(texts.cancel)
            .on_click(on_store(|store, _| store.forb.stop_waiting_for_downloads()));
        let title = div()
            .flex_1()
            .min_w_0()
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(widgets::paragraph(texts.blocked_downloads, cx)),
            )
            .child(widgets::hint(texts.blocked_downloads_hint, cx));
        let title = widgets::row(cx).gap(px(10.)).child(title).child(cancel);
        Some(
            widgets::strip(look(cx).panel, cx)
                .flex_col()
                .items_stretch()
                .text_size(text_size(13.))
                .child(title)
                .child(rows),
        )
    }

    /// What the player has to do so that Forb can update itself.
    fn copy_hint(&self, cx: &App) -> Option<impl IntoElement> {
        if !self.store.read(cx).says_that_its_a_copy {
            return None;
        }
        let close = Button::new("close-copy-hint")
            .ghost()
            .xsmall()
            .icon(IconName::Close)
            .tooltip(texts(cx).close)
            .accessibility_label(texts(cx).close)
            .on_click(on_store(|store, cx| {
                store.says_that_its_a_copy = false;
                cx.notify();
            }));
        let text = widgets::paragraph(texts(cx).error_runs_as_copy, cx);
        Some(
            widgets::strip(look(cx).panel, cx)
                .text_size(text_size(13.))
                .child(div().flex_1().min_w_0().child(text))
                .child(close),
        )
    }

    /// A newer version of Forb, and what to do about it.
    fn forb_update(&self, cx: &App) -> Option<impl IntoElement + use<>> {
        let texts = texts(cx);
        let store = self.store.read(cx);
        let update = store.forb_update.as_ref()?;
        let (text, button) = match store.forb_update_state {
            ForbUpdateState::Hidden => return None,
            ForbUpdateState::Installed => {
                let restart = Button::new("restart-forb")
                    .primary()
                    .small()
                    .label(texts.restart)
                    .on_click(|_, _, cx| ui::restart(cx));
                (texts.forb_updated.to_owned(), restart)
            }
            state => {
                let page = update.page.clone();
                let button = Button::new("update-forb").primary().small();
                let button = if update.can_install() {
                    button
                        .label(texts.update)
                        .loading(state == ForbUpdateState::Installing)
                        .on_click(on_store(Store::install_forb_update))
                } else {
                    button
                        .label(texts.open)
                        .on_click(move |_, _, cx| cx.open_url(&page))
                };
                ((texts.new_forb)(&update.version), button)
            }
        };
        let page = update.page.clone();
        let notes = Button::new("forb-notes")
            .ghost()
            .small()
            .label(texts.whats_new)
            .on_click(move |_, _, cx| cx.open_url(&page));
        let close = Button::new("hide-forb-update")
            .ghost()
            .xsmall()
            .icon(IconName::Close)
            .tooltip(texts.close)
            .accessibility_label(texts.close)
            .on_click(on_store(|store, cx| {
                store.forb_update_state = ForbUpdateState::Hidden;
                cx.notify();
            }));
        Some(
            widgets::strip(look(cx).panel, cx)
                .child(div().flex_1().min_w_0().truncate().child(full_text(text)))
                .child(notes)
                .child(button)
                .child(close),
        )
    }

    /// The instance that's shown.
    fn instance(&self, cx: &App) -> Option<Entity<InstancePage>> {
        match &self.store.read(cx).page {
            Page::Instance(id) => self.instances.get(id).cloned(),
            _ => None,
        }
    }

    /// Goes back inside of an instance, returning whether that changed anything.
    fn go_back(&self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let page = self.instance(cx);
        page.is_some_and(|page| page.update(cx, |page, cx| page.go_back(window, cx)))
    }

    /// Focuses the search field of the page, if it has one.
    fn find(&self, window: &mut Window, cx: &mut Context<Self>) {
        match &self.store.read(cx).page {
            Page::Home => self.home.update(cx, |it, cx| it.find(window, cx)),
            Page::Screenshots => {
                if let Some(screenshots) = &self.screenshots {
                    screenshots.update(cx, |it, cx| it.find(window, cx));
                }
            }
            Page::NewInstance => {
                if let Some(page) = &self.new_instance {
                    page.update(cx, |it, cx| it.find(window, cx));
                }
            }
            Page::Instance(_) => {
                if let Some(page) = self.instance(cx) {
                    page.update(cx, |it, cx| it.find(window, cx));
                }
            }
            _ => {}
        }
    }

    /// The messages between the page and the progress bar, if there are any.
    fn strips(&self, cx: &App) -> Option<Div> {
        let problem_strip = self.problem(cx).map(IntoElement::into_any_element);
        let update_strip = self.forb_update(cx).map(IntoElement::into_any_element);
        let copy_strip = self.copy_hint(cx).map(IntoElement::into_any_element);
        let blocked_strip = self
            .blocked_downloads(cx)
            .map(IntoElement::into_any_element);
        let strips = [problem_strip, blocked_strip, copy_strip, update_strip];
        let strips: Vec<_> = strips.into_iter().flatten().collect();
        (!strips.is_empty()).then(|| {
            div()
                .flex_none()
                .px(widgets::MARGIN)
                .py(px(8.))
                .flex()
                .flex_col()
                .gap(px(8.))
                .children(strips)
        })
    }

    /// The layers behind everything: the picture, and the theme's colours over it.
    fn background(&self, window: &Window, cx: &App) -> Vec<Div> {
        let store = self.store.read(cx);
        let look = look(cx);
        let background = store.settings.appearance.background.clone();
        let has_gradient = background.unwrap_or_default() == Background::Gradient;
        let background_picture = store.background().filter(|_| !has_gradient);
        let background_picture = background_picture.map(|it| {
            let layer = |it| {
                img(it)
                    .absolute()
                    .inset_0()
                    .size_full()
                    .object_fit(ObjectFit::Cover)
            };
            // Blue under a yellow theme would only be grey.
            let grey = look.is_tinted.then(|| layer(it.clone()).grayscale(true));
            let strength = if look.is_tinted {
                TINTED_PICTURE_OPACITY
            } else {
                1.
            };
            div()
                .absolute()
                .inset_0()
                .children(grey)
                .child(layer(it).opacity(strength))
        });
        let color_layers: Vec<_> = if has_gradient {
            look.gradient(window.viewport_size().width).into()
        } else {
            let tint = look.window.opacity(look.tint);
            vec![div().absolute().inset_0().bg(tint)]
        };
        background_picture.into_iter().chain(color_layers).collect()
    }

    /// Lets `root` run the actions of shortcuts and menus, and open dropped files.
    fn listen(&self, root: Div, cx: &mut Context<Self>) -> Div {
        root.on_action(cx.listener(|this, _: &NewInstance, _, cx| {
            this.open(Page::NewInstance, cx);
        }))
        .on_action(cx.listener(|this, _: &OpenSettings, _, cx| {
            this.open(Page::Settings, cx);
        }))
        .on_action(cx.listener(|this, _: &GoBack, window, cx| {
            this.go_back(window, cx);
        }))
        .on_action(cx.listener(|this, _: &PageBefore, window, cx| {
            if !this.go_back(window, cx) {
                this.store.update(cx, Store::open_before);
            }
        }))
        .on_action(cx.listener(|this, _: &Find, window, cx| this.find(window, cx)))
        .on_action(cx.listener(|this, _: &Play, window, cx| {
            let page = this.instance(cx).filter(|_| this.focus.is_focused(window));
            match page {
                Some(page) => page.update(cx, |page, cx| page.play(cx)),
                // A button or a field needs the key.
                None => cx.propagate(),
            }
        }))
        .on_action(cx.listener(|this, tab: &ShowTab, _, cx| {
            this.store.update(cx, |store, cx| store.show_tab(tab.0, cx));
        }))
        .on_action(cx.listener(|this, _: &NextTab, _, cx| {
            this.store
                .update(cx, |store, cx| store.show_neighbor(Neighbor::Next, cx));
        }))
        .on_action(cx.listener(|this, _: &PreviousTab, _, cx| {
            this.store
                .update(cx, |store, cx| store.show_neighbor(Neighbor::Previous, cx));
        }))
        .on_action(cx.listener(|this, _: &OpenClosedTab, _, cx| {
            this.store.update(cx, Store::open_closed);
        }))
        .on_action(|_: &About, window, cx| about::show(window, cx))
        .on_action(|_: &Minimize, window, _| window.minimize_window())
        .on_action(|_: &Zoom, window, _| window.zoom_window())
        .on_action(cx.listener(|this, _: &CloseTab, _, cx| {
            this.store.update(cx, |store, cx| {
                let page = store.page.clone();
                store.close(&page, cx);
            });
        }))
        .on_drop(cx.listener(|this, files: &ExternalPaths, _, cx| {
            let paths = files.paths().to_vec();
            this.store
                .update(cx, |store, cx| store.open_files(paths, cx));
        }))
    }

    /// Opens `page`.
    fn open(&mut self, page: Page, cx: &mut Context<Self>) {
        self.store.update(cx, |store, cx| store.open(page, cx));
    }
}

impl Render for MainWindow {
    /// Draws the background, and on it the top bar, the page, messages and the progress bar.
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page = self.page(window, cx);
        let strips = self.strips(cx);
        let background = self.background(window, cx);
        let store = self.store.read(cx);
        let top_bar = top_bar(store, &self.load_chip, &self.tab_scroll, window, cx);

        let root = div()
            .size_full()
            .relative()
            .bg(look(cx).window)
            .flex()
            .flex_col()
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .text_size(text_size(13.))
            .text_color(cx.theme().foreground)
            .text_start(cx);
        self.listen(root, cx)
            .children(background)
            .child(top_bar)
            .child(div().relative().flex_1().min_h_0().child(page))
            // Above the page, they would move what the player is about to click.
            .children(strips)
            .child(self.progress_bar.clone())
    }
}

/// Shown when Forb can't start.
pub(crate) struct FailedWindow {
    pub(crate) error: ForbError,
}

impl FailedWindow {
    /// What the player can do if the folder with Forb's files isn't there.
    fn ways_out(&self, cx: &mut Context<Self>) -> Option<Div> {
        if !matches!(self.error, ForbError::NoDataFolder(_)) {
            return None;
        }
        let texts = texts(cx);
        let retry = Button::new("try-again")
            .primary()
            .label(texts.try_again_now)
            .on_click(|_, _, cx| cx.restart());
        let choose = Button::new("choose-folder")
            .label(texts.choose_other_folder)
            .on_click(cx.listener(|_, _, _, cx| {
                ui::choose_one(ui::Wanted::Folder, cx, |this, folder, cx| {
                    this.use_folder(Some(&folder), cx);
                });
            }));
        let start_fresh = Button::new("start-fresh")
            .label(texts.start_fresh)
            .on_click(cx.listener(|this, _, _, cx| this.use_folder(None, cx)));
        let buttons = widgets::row(cx)
            .gap(px(10.))
            .child(retry)
            .child(choose)
            .child(start_fresh);
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(12.))
                .child(buttons)
                .child(widgets::hint(texts.start_fresh_hint, cx)),
        )
    }

    /// Restarts Forb with its files in `folder`, or in the default place.
    fn use_folder(&mut self, folder: Option<&Path>, cx: &mut Context<Self>) {
        match Dir::use_folder(folder) {
            Ok(()) => cx.restart(),
            Err(error) => self.error = error,
        }
        cx.notify();
    }
}

impl Render for FailedWindow {
    /// Draws what went wrong and what the player can do about it.
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let texts = texts(cx);
        div()
            .size_full()
            .bg(look(cx).window)
            .text_color(look(cx).text)
            .flex()
            .flex_col()
            .text_start(cx)
            .child(TitleBar::new().h(TOP_BAR))
            .child(
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .px(px(40.))
                    .pt(px(80.))
                    .child(widgets::title(texts.cannot_start, cx))
                    .child(widgets::paragraph(texts.error(&self.error), cx))
                    .children(self.ways_out(cx)),
            )
    }
}
