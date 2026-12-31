//! Screenshots, on their own page and in the panel of an instance.

mod grid;
mod tools;

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
};

use forb_core::{Appearance, InstanceId, Screenshot};
use gpui_kit::{
    component::{
        VirtualListScrollHandle,
        input::InputState,
        slider::{SliderEvent, SliderState},
        v_virtual_list,
    },
    *,
};

use crate::{
    pages::instance::panel::Space,
    store::Store,
    texts::texts,
    ui,
    widgets::{self},
};

/// How many pixels the small copies of screenshots have.
const SMALL: (u32, u32) = (460, 280);

/// A small copy of a screenshot.
struct Small {
    /// How many pixels it can have, or will have.
    detail: (u32, u32),
    /// `None` while the first one is being made.
    picture: Option<Arc<RenderImage>>,
    /// Whether the file isn't a picture that Forb can read.
    is_broken: bool,
}

/// A line of the list.
enum Line {
    /// The instance of the ones below, and how many there are.
    Title(InstanceId, usize),
    /// Screenshots by their place in `ScreenshotsPage::all`.
    Pictures(Vec<usize>),
}

/// The screenshots of every instance, or of one in its panel.
pub(crate) struct ScreenshotsPage {
    store: Entity<Store>,
    /// The only instance whose screenshots are shown.
    only: Option<InstanceId>,
    /// Whether a click puts a screenshot into the window of its instance.
    chooses: bool,
    space: Space,
    /// How wide the panel was when it was drawn last.
    width: Pixels,
    /// `None` until they were found.
    all: Option<Vec<(InstanceId, Screenshot)>>,
    /// By path.
    small: HashMap<PathBuf, Small>,
    /// How many pixels they have at most.
    detail: (u32, u32),
    chosen: HashSet<PathBuf>,
    columns: usize,
    lines: Vec<Line>,
    /// The list would make a new one whenever it's drawn, and be at the top again.
    scroll: VirtualListScrollHandle,
    search: Entity<InputState>,
    size: Entity<SliderState>,
    _subscriptions: [Subscription; 5],
}

impl ScreenshotsPage {
    /// Creates the page, or the panel of the instance `only`.
    pub(crate) fn new(
        store: &Entity<Store>,
        only: Option<InstanceId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = ui::line("", texts(cx).common.search, window, cx);
        let size = store.read(cx).settings.appearance.screenshot_size();
        let sizes = Appearance::SCREENSHOT_SIZES;
        let size = cx.new(|_| {
            SliderState::new()
                .min(*sizes.start() as f32)
                .max(*sizes.end() as f32)
                .step(10.)
                .default_value(size as f32)
        });
        let [store_changes, returns] =
            ui::on_file_changes(store, window, cx, |this: &mut Self, cx| this.read(cx));
        let subscriptions = [
            cx.observe(&search, |_, _, cx| cx.notify()),
            cx.subscribe(&size, |this, _, event, cx| {
                if let SliderEvent::Change(value) = event {
                    let size = value.end() as u32;
                    this.store.update(cx, |store, cx| {
                        store.change_settings(cx, |settings| {
                            settings.appearance.screenshot_size = Some(size);
                        });
                    });
                }
            }),
            store_changes,
            returns,
            cx.on_release(|this: &mut Self, cx| {
                for (_, small) in this.small.drain() {
                    if let Some(picture) = small.picture {
                        cx.drop_image(picture, None);
                    }
                }
            }),
        ];
        let page = Self {
            store: store.clone(),
            only,
            chooses: false,
            space: Space::Large,
            width: px(0.),
            all: None,
            small: HashMap::new(),
            detail: SMALL,
            chosen: HashSet::new(),
            columns: 1,
            lines: Vec::new(),
            scroll: VirtualListScrollHandle::new(),
            search,
            size,
            _subscriptions: subscriptions,
        };
        page.read(cx);
        page
    }

    /// The page in a dialog where the player picks the picture for the instance's window.
    pub(crate) fn to_choose(
        store: &Entity<Store>,
        id: InstanceId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            chooses: true,
            space: Space::Narrow,
            ..Self::new(store, Some(id), window, cx)
        }
    }

    /// Reads the screenshots again.
    fn read(&self, cx: &mut Context<Self>) {
        let forb = self.store.read(cx).forb.clone();
        ui::run(
            cx,
            async move { forb.all_screenshots().await },
            |this, found, cx| match found {
                Ok(mut found) => {
                    if let Some(only) = &this.only {
                        found.retain(|(id, _)| id == only);
                    }
                    this.chosen
                        .retain(|path| found.iter().any(|(_, it)| it.path == *path));
                    this.all = Some(found);
                }
                Err(error) => ui::show_problem(error, cx),
            },
        )
        .detach();
    }

    /// Changes how much space the panel has.
    pub(crate) fn set_space(&mut self, space: Space, cx: &mut Context<Self>) {
        if self.space != space {
            self.space = space;
            self.chosen.clear();
            cx.notify();
        }
    }

    /// How many screenshots there are, once that's known.
    pub(crate) fn count(&self) -> Option<usize> {
        self.all.as_ref().map(Vec::len)
    }

    /// Lets the player type what to search for.
    pub(crate) fn find(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.chosen.is_empty() && self.count() != Some(0) {
            ui::focus(&self.search, window, cx);
        }
    }
}

/// The name of a screenshot's file.
fn name_of(screenshot: &Path) -> String {
    let name = screenshot.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

impl Render for ScreenshotsPage {
    /// Draws the tools and the screenshots.
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let texts = texts(cx);
        // Another page can have changed it.
        let chosen_size = self.store.read(cx).settings.appearance.screenshot_size() as f32;
        if self.size.read(cx).value().end() != chosen_size {
            self.size
                .update(cx, |it, cx| it.set_value(chosen_size, window, cx));
        }
        let sizes = self.arrange(window, cx);
        let message = match self.count() {
            Some(0) => Some(texts.screenshots.no_screenshots),
            Some(_) if self.lines.is_empty() => Some(texts.common.no_matches),
            _ => None,
        };
        let empty = message.map(|it| widgets::quiet(it, cx).pt(px(4.)));
        let lines = v_virtual_list(
            cx.entity(),
            "gallery",
            Rc::new(sizes),
            |this, range, _, cx| this.rows(range, cx),
        )
        .track_scroll(&self.scroll);
        let view = cx.weak_entity();
        // The width of a panel depends on the window and on its place.
        let measure = canvas(
            move |bounds, _, cx| {
                let _ = view.update(cx, |this, cx| {
                    if this.width != bounds.size.width {
                        this.width = bounds.size.width;
                        cx.notify();
                    }
                });
            },
            |_, (), _, _| {},
        );
        let list = div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .child(measure.absolute().size_full())
            .children(empty)
            .child(div().flex_1().min_h_0().child(lines.size_full()));
        if self.only.is_some() {
            return list;
        }
        let header = widgets::header(texts.common.screenshots, cx).children(self.tools(cx));
        widgets::fixed_page(header).child(
            widgets::card(cx)
                .flex_1()
                .min_h_0()
                .px(widgets::PAGE_MARGIN)
                .pt(px(20.))
                .child(list),
        )
    }
}
