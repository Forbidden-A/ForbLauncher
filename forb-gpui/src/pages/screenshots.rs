//! Screenshots, on their own page and in the panel of an instance.

use std::{
    collections::{HashMap, HashSet},
    fs,
    ops::Range,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
};

use forb_core::{Appearance, InstanceId, Scenery, Screenshot, ScreenshotSort, arrange_screenshots};
use gpui_kit::{
    assets,
    base::LogicalStyledExt,
    component::{
        ActiveTheme, Icon, IconName, Sizable, VirtualListScrollHandle, WindowExt,
        button::{Button, ButtonVariants},
        checkbox::Checkbox,
        input::{Input, InputState},
        menu::DropdownMenu,
        slider::{Slider, SliderEvent, SliderState},
        tooltip::Tooltip,
        v_virtual_list,
    },
    prelude::FluentBuilder,
    *,
};

use crate::{
    pages::instance::panel::Space,
    pictures,
    store::Store,
    texts::texts,
    theme::{RADIUS, at_least, look},
    ui, viewer,
    widgets::{self, CONTROL_HEIGHT},
};

/// The space between two screenshots, and in a small panel.
const GAP: Pixels = px(14.);
const SMALL_GAP: Pixels = px(10.);
/// How high a picture is for its width.
const SHAPE: f32 = 0.6;
/// What's below a picture.
const ABOUT: Pixels = px(36.);
/// The name of an instance above its screenshots.
const TITLE: Pixels = px(44.);
/// How wide and high a screenshot in a small panel is, about.
const SMALL_COLUMN: f32 = 170.;
const SMALL_ROW: Pixels = px(126.);
/// How many pixels the small copies have, and the ones for bigger places.
const SMALL: (u32, u32) = (460, 280);
const BIG: (u32, u32) = (1000, 600);
/// From this width on, the small copies would look blurry.
const NEEDS_BIG: Pixels = px(300.);
/// Pictures further away than this many rows are forgotten.
const NEAR: usize = 6;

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
    file_changes: u64,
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
        let search = ui::line("", texts(cx).search, window, cx);
        let size = store.read(cx).settings.appearance.screenshot_size();
        let sizes = Appearance::SCREENSHOT_SIZES;
        let size = cx.new(|_| {
            SliderState::new()
                .min(*sizes.start() as f32)
                .max(*sizes.end() as f32)
                .step(10.)
                .default_value(size as f32)
        });
        let subscriptions = [
            cx.observe(&search, |_, _, cx| cx.notify()),
            cx.subscribe(&size, |this, _, event, cx| {
                if let SliderEvent::Change(value) = event {
                    let size = value.end() as u32;
                    this.store.update(cx, |store, cx| {
                        store.change_settings(cx, |it| {
                            it.appearance.screenshot_size = Some(size);
                        });
                    });
                }
            }),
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
                for (_, small) in this.small.drain() {
                    if let Some(picture) = small.picture {
                        cx.drop_image(picture, None);
                    }
                }
            }),
        ];
        let page = Self {
            file_changes: store.read(cx).file_changes,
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

    /// For a dialog where the player picks the one for the instance's window.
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
            self.search.update(cx, |it, cx| it.focus(window, cx));
        }
    }

    /// Puts what's shown into lines, returning how high each one is.
    fn arrange(&mut self, window: &Window, cx: &App) -> Vec<Size<Pixels>> {
        let is_large = self.space == Space::Large;
        let store = self.store.read(cx);
        let appearance = &store.settings.appearance;
        let (column, gap) = if is_large {
            (appearance.screenshot_size() as f32, GAP)
        } else {
            (SMALL_COLUMN, SMALL_GAP)
        };
        let width = if self.width > px(0.) {
            self.width
        } else {
            widgets::content_size(window).width
        };
        self.columns = ((f32::from(width) / column).round() as usize).max(1);
        let columns = self.columns as f32;
        let cell = (width - gap * (columns - 1.)) / columns;
        let row = if is_large {
            (cell * SHAPE).round() + ABOUT + gap
        } else {
            SMALL_ROW
        };
        self.detail = if is_large && cell > NEEDS_BIG {
            BIG
        } else {
            SMALL
        };

        let search = if is_large {
            ui::text_of(&self.search, cx).to_lowercase()
        } else {
            String::new()
        };
        let is_grouped = self.only.is_none() && appearance.groups_screenshots();
        let sort = appearance.screenshot_sort.filter(|_| is_large);
        let all = self.all.as_deref().unwrap_or_default();
        let has = |text: &str| text.to_lowercase().contains(&search);
        let shows = |id: &InstanceId, it: &Screenshot| {
            let instance = store.instances.get(id).filter(|_| self.only.is_none());
            has(&name_of(&it.path)) || instance.is_some_and(|it| has(&it.name))
        };
        let groups = arrange_screenshots(all, sort.unwrap_or_default(), is_grouped, shows);
        let mut lines = Vec::new();
        for group in groups {
            if is_grouped {
                lines.push(Line::Title(all[group[0]].0.clone(), group.len()));
            }
            let rows = group.chunks(self.columns);
            lines.extend(rows.map(|it| Line::Pictures(it.to_vec())));
        }
        self.lines = lines;
        let heights = self.lines.iter().map(|it| match it {
            Line::Title(..) => at_least(TITLE),
            Line::Pictures(_) => row,
        });
        heights.map(|it| size(width, it)).collect()
    }

    /// The files of the pictures in some lines.
    fn pictures_in(&self, lines: Range<usize>) -> Vec<PathBuf> {
        let all = self.all.as_deref().unwrap_or_default();
        let lines = self.lines.get(lines).unwrap_or_default().iter();
        let pictures = lines.flat_map(|it| match it {
            Line::Title(..) => &[][..],
            Line::Pictures(pictures) => pictures,
        });
        let pictures = pictures.filter_map(|it| all.get(*it));
        pictures.map(|(_, it)| it.path.clone()).collect()
    }

    /// Makes the small pictures around the visible lines, and forgets the others.
    fn load_near(&mut self, lines: &Range<usize>, cx: &mut Context<Self>) {
        let first = lines.start.saturating_sub(NEAR);
        let last = (lines.end + NEAR).min(self.lines.len());
        let near: HashSet<_> = self.pictures_in(first..last).into_iter().collect();
        self.small.retain(|path, small| {
            let keep = near.contains(path);
            if !keep && let Some(picture) = small.picture.take() {
                cx.drop_image(picture, None);
            }
            keep
        });

        let detail = self.detail;
        for path in self.pictures_in(lines.clone()) {
            // The blurry one stays until there's a better one.
            let old = match self.small.get(&path) {
                Some(it) if it.detail.0 >= detail.0 => continue,
                Some(it) => it.picture.clone(),
                None => None,
            };
            let new = Small {
                detail,
                picture: old,
                is_broken: false,
            };
            self.small.insert(path.clone(), new);
            let picture = {
                let path = path.clone();
                async move { pictures::small_file(&path, detail) }
            };
            ui::run(cx, picture, move |this, picture, cx| {
                let Some(picture) = picture else {
                    if let Some(small) = this.small.get_mut(&path) {
                        small.is_broken = true;
                    }
                    return;
                };
                let unused = match this.small.get_mut(&path) {
                    Some(it) if it.detail == detail => it.picture.replace(picture),
                    // The player scrolled on, or already wants a better one.
                    _ => Some(picture),
                };
                if let Some(unused) = unused {
                    cx.drop_image(unused, None);
                }
            })
            .detach();
        }
    }

    /// The files that the page shows, in its order.
    fn shown_pictures(&self) -> Vec<PathBuf> {
        let all = self.all.as_deref().unwrap_or_default();
        let pictures = self.lines.iter().flat_map(|it| match it {
            Line::Title(..) => &[],
            Line::Pictures(pictures) => pictures.as_slice(),
        });
        let pictures = pictures.filter_map(|it| all.get(*it));
        pictures.map(|(_, it)| it.path.clone()).collect()
    }

    /// The visible lines, loading the pictures around them.
    fn rows(&mut self, range: Range<usize>, cx: &mut Context<Self>) -> Vec<Div> {
        // The list also asks for its first line alone to measure it, where loading what's near
        // would forget the pictures that are visible further down.
        let is_measured = range == (0..1) && self.lines.len() > 1;
        if !is_measured {
            self.load_near(&range, cx);
        }
        let lines = self.lines.get(range).unwrap_or_default().iter();
        lines
            .map(|it| match it {
                Line::Title(id, count) => self.group_title(id, *count, cx),
                Line::Pictures(pictures) => self.row(pictures, cx),
            })
            .collect()
    }

    /// The name of an instance above its screenshots.
    fn group_title(&self, id: &InstanceId, count: usize, cx: &App) -> Div {
        let instance = self.store.read(cx).instances.get(id);
        let tile = instance.map(|it| widgets::instance_tile(it, px(24.), cx));
        let name = instance.map(|it| it.name.clone()).unwrap_or_default();
        widgets::row(cx)
            .size_full()
            .pb(px(8.))
            .gap(px(9.))
            .children(tile)
            .child(widgets::heading(16., name).truncate())
            .child(widgets::note(count.to_string(), cx))
    }

    /// One line of pictures.
    fn row(&self, pictures: &[usize], cx: &Context<Self>) -> Div {
        let is_large = self.space == Space::Large;
        let all = self.all.as_deref().unwrap_or_default();
        let cells = (0..self.columns).map(|column| {
            let index = pictures.get(column).copied();
            match index.and_then(|it| Some((it, all.get(it)?))) {
                Some((index, (id, it))) if is_large => {
                    self.cell(index, id, it, cx).into_any_element()
                }
                Some((index, (id, it))) => self.picture(index, id, it, cx).into_any_element(),
                None => div().flex_1().into_any_element(),
            }
        });
        let gap = if is_large { GAP } else { SMALL_GAP };
        div()
            .size_full()
            .pb(gap)
            .flex()
            .flex_row_dir(cx)
            .gap(gap)
            .children(cells)
    }

    /// A picture with its age, checkbox and menu.
    fn cell(
        &self,
        index: usize,
        id: &InstanceId,
        screenshot: &Screenshot,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let texts = texts(cx);
        let path = screenshot.path.clone();
        let instance = self
            .store
            .read(cx)
            .instances
            .get(id)
            .map(|it| it.name.clone())
            .unwrap_or_default();
        let is_chosen = self.chosen.contains(&path);
        let choose = Checkbox::new(("choose-screenshot", index))
            .checked(is_chosen)
            .accessibility_label((texts.choose_this)(&name_of(&path)))
            .on_change({
                let path = path.clone();
                cx.listener(move |this, on: &bool, _, cx| {
                    if *on {
                        this.chosen.insert(path.clone());
                    } else {
                        this.chosen.remove(&path);
                    }
                    cx.notify();
                })
            });
        let menu = screenshot_menu(("screenshot-menu", index), id, &path, cx);
        let ago = (texts.ago)(widgets::since(screenshot.taken_at));
        // The title says it already, and a panel only has one.
        let is_grouped = self.store.read(cx).settings.appearance.groups_screenshots();
        let instance = (self.only.is_none() && !is_grouped).then_some(instance);
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(self.picture(index, id, screenshot, cx))
            .child(
                widgets::row(cx)
                    .flex_none()
                    .gap(px(8.))
                    .child(choose)
                    .child(
                        widgets::facts(instance.into_iter().chain([ago]), cx)
                            .flex_1()
                            .min_w_0(),
                    )
                    .child(menu),
            )
    }

    /// A picture that a click enlarges.
    fn picture(
        &self,
        index: usize,
        id: &InstanceId,
        screenshot: &Screenshot,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let view = cx.weak_entity();
        let (id, path) = (id.clone(), screenshot.path.clone());
        let chooses = self.chooses;
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let picture = self.small.get(&path).and_then(|it| it.picture.clone());
        let is_broken = self.small.get(&path).is_some_and(|it| it.is_broken);
        let broken = (is_broken && picture.is_none()).then(|| {
            div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(6.))
                .child(Icon::new(gpui_kit::assets::IconName::ImageOff).with_size(px(22.)))
                .child(widgets::note(texts(cx).world_broken, cx))
        });
        let is_chosen = self.chosen.contains(&path);
        div()
            .id(("gallery", index))
            .role(Role::Button)
            .aria_label(SharedString::from(name.into_owned()))
            .flex_1()
            .min_w_0()
            .min_h_0()
            .rounded(RADIUS)
            .overflow_hidden()
            .bg(look(cx).card)
            .cursor_pointer()
            .when(is_chosen, |it| it.border_2().border_color(look(cx).accent))
            .on_click(move |_, window, cx| {
                if chooses {
                    show_in_window(&id, &path, cx);
                    window.close_dialog(cx);
                } else {
                    let _ = view.update(cx, |this, cx| {
                        let shown = this.shown_pictures();
                        let index = shown.iter().position(|it| *it == path).unwrap_or_default();
                        let shown = shown.into_iter().map(|path| viewer::Shown {
                            title: Some(name_of(&path)),
                            source: viewer::Source::File(path),
                        });
                        viewer::show(shown.collect(), index, window, cx);
                    });
                }
            })
            .children(broken)
            .children(picture.map(|it| {
                img(it)
                    .size_full()
                    .rounded(RADIUS)
                    .object_fit(ObjectFit::Cover)
            }))
    }

    /// The search, the order and the size, or what can be done with the chosen ones.
    pub(crate) fn tools(&self, cx: &mut Context<Self>) -> Option<Div> {
        // Otherwise, a search could hide a chosen one before it's deleted.
        if let Some(chosen) = self.chosen_bar(cx) {
            return Some(chosen);
        }
        if self.count().unwrap_or_default() == 0 {
            return None;
        }
        let texts = texts(cx);
        let look = look(cx);
        let background = if self.only.is_some() {
            look.card
        } else {
            look.panel
        };
        let search = widgets::row(cx)
            .h(CONTROL_HEIGHT)
            .w(px(190.))
            .px(px(4.))
            .rounded(RADIUS)
            .bg(background)
            .child(
                Input::new(&self.search)
                    .appearance(false)
                    .cleanable(true)
                    .prefix(
                        Icon::new(IconName::Search)
                            .with_size(px(16.))
                            .text_color(cx.theme().muted_foreground),
                    ),
            );
        let appearance = &self.store.read(cx).settings.appearance;
        let sort = appearance.screenshot_sort.unwrap_or_default();
        let is_grouped = appearance.groups_screenshots();
        let can_group = self.only.is_none();
        let sort = Button::new("sort-screenshots")
            .h(CONTROL_HEIGHT)
            .px(px(12.))
            .border_0()
            .bg(background)
            .font_weight(FontWeight::SEMIBOLD)
            .icon(Icon::new(assets::IconName::ArrowUpDown).with_size(px(16.)))
            .label(texts.screenshot_sort(sort))
            .tooltip(texts.sort_by)
            .dropdown_menu(move |menu, _, _| {
                let menu = ScreenshotSort::ALL.into_iter().fold(menu, |menu, choice| {
                    let item = ui::store_item(texts.screenshot_sort(choice), move |store, cx| {
                        store.change_settings(cx, |it| {
                            it.appearance.screenshot_sort = Some(choice);
                        });
                    });
                    menu.item(item.checked(choice == sort))
                });
                if !can_group {
                    return menu;
                }
                let group = ui::store_item(texts.group_by_instance, move |store, cx| {
                    store.change_settings(cx, |it| {
                        it.appearance.screenshot_groups = Some(!is_grouped);
                    });
                });
                menu.separator().item(group.checked(is_grouped))
            });
        let size = div()
            .id("screenshot-size")
            .flex_none()
            .w(px(110.))
            .tooltip(move |window, cx| Tooltip::new(texts.picture_size).build(window, cx))
            .child(Slider::new(&self.size).accessibility_label(texts.picture_size));
        Some(
            widgets::row(cx)
                .flex_none()
                .gap(px(10.))
                .child(size)
                .child(sort)
                .child(search),
        )
    }

    /// What can be done with the chosen screenshots.
    fn chosen_bar(&self, cx: &mut Context<Self>) -> Option<Div> {
        if self.chosen.is_empty() {
            return None;
        }
        let texts = texts(cx);
        let clear = Button::new("choose-none")
            .ghost()
            .small()
            .label(texts.cancel)
            .on_click(cx.listener(|this, _, _, cx| {
                this.chosen.clear();
                cx.notify();
            }));
        let delete = Button::new("delete-screenshots")
            .small()
            .label(texts.move_to_trash)
            .on_click(cx.listener(|this, _, window, cx| {
                let names: Vec<_> = this.chosen.iter().map(|it| name_of(it)).collect();
                let view = cx.weak_entity();
                let work = move |_: &mut Window, cx: &mut App| {
                    let _ = view.update(cx, |this: &mut Self, cx| {
                        let paths = this.chosen.drain().collect();
                        this.store.update(cx, |store, cx| {
                            store.run_file_command(cx, move |forb| async move {
                                forb.delete_screenshots(paths).await
                            });
                        });
                    });
                };
                ui::ask_to_trash(&names, work, window, cx);
            }));
        Some(
            widgets::row(cx)
                .gap(px(8.))
                .child(widgets::note((texts.chosen)(self.chosen.len()), cx))
                .child(clear)
                .child(delete),
        )
    }
}

/// The name of a screenshot's file.
fn name_of(screenshot: &Path) -> String {
    let name = screenshot.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

/// Puts a screenshot into the window of its instance.
fn show_in_window(id: &InstanceId, path: &Path, cx: &mut App) {
    let id = id.clone();
    let scenery = Scenery::Screenshot(name_of(path));
    ui::run_command(cx, move |forb| async move {
        forb.set_scenery(&id, &scenery).await
    });
}

/// What can be done with a screenshot of the instance `of`.
fn screenshot_menu(
    id: impl Into<ElementId>,
    of: &InstanceId,
    path: &Path,
    cx: &App,
) -> impl IntoElement {
    let (of, name, path) = (of.clone(), name_of(path), path.to_path_buf());
    ui::more_menu(id, Some(&name), cx, move |menu, _, cx| {
        let texts = texts(cx);
        let own = || path.clone();
        let (copied, renamed, uploaded, shown, deleted) = (own(), own(), own(), own(), own());
        let (of, used) = (of.clone(), own());
        menu.item(ui::item(texts.show_in_window, move |_, cx| {
            show_in_window(&of, &used, cx);
        }))
        .item(ui::item(texts.copy_picture, move |_, cx| {
            match fs::read(&copied) {
                Ok(bytes) => {
                    let picture = Image::from_bytes(ImageFormat::Png, bytes);
                    ui::copy(ClipboardItem::new_image(&picture), cx);
                }
                Err(error) => ui::show_problem(error.into(), cx),
            }
        }))
        .item(ui::item(texts.rename, move |window, cx| {
            let path = renamed.clone();
            let name = path
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            ui::ask_text(
                texts.rename,
                None,
                &name,
                texts.save,
                move |name, _, cx| {
                    let path = path.clone();
                    Store::global(cx).update(cx, |store, cx| {
                        store.run_file_command(cx, move |forb| async move {
                            forb.rename_screenshot(&path, &name).await
                        });
                    });
                },
                window,
                cx,
            );
        }))
        .item(ui::item(texts.upload_picture, move |window, cx| {
            let path = uploaded.clone();
            ui::confirm(
                texts.upload_picture,
                texts.upload_picture_details,
                texts.upload,
                false,
                move |_, cx| {
                    let path = path.clone();
                    Store::global(cx).update(cx, |store, cx| {
                        store.upload(cx, move |forb| async move {
                            forb.upload_screenshot(&path).await
                        });
                    });
                },
                window,
                cx,
            );
        }))
        .item(ui::item(texts.show_file, move |_, cx| {
            cx.reveal_path(&shown);
        }))
        .separator()
        .item(
            ui::item(texts.move_to_trash, move |window, cx| {
                let name = name_of(&deleted);
                let deleted = deleted.clone();
                let work = move |_: &mut Window, cx: &mut App| {
                    let paths = vec![deleted.clone()];
                    Store::global(cx).update(cx, |store, cx| {
                        store.run_file_command(cx, move |forb| async move {
                            forb.delete_screenshots(paths).await
                        });
                    });
                };
                ui::ask_to_trash(&[name], work, window, cx);
            })
            .danger(),
        )
    })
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
        let empty = match self.count() {
            Some(0) => Some(texts.no_screenshots),
            Some(_) if self.lines.is_empty() => Some(texts.no_matches),
            _ => None,
        };
        let empty = empty.map(|it| widgets::quiet(it, cx).pt(px(4.)));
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
        let header = widgets::header(texts.screenshots, cx).children(self.tools(cx));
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
