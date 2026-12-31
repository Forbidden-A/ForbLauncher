//! The lines with the pictures, which are only loaded near the visible ones.

use std::{collections::HashSet, ops::Range, path::PathBuf};

use forb_core::{InstanceId, Screenshot, arrange_screenshots};
use gpui_kit::{
    base::LogicalStyledExt,
    component::{Icon, Sizable, WindowExt, checkbox::Checkbox},
    prelude::FluentBuilder,
    *,
};

use super::{
    Line, SMALL, ScreenshotsPage, Small, name_of,
    tools::{screenshot_menu, show_in_window},
};
use crate::{
    dialogs,
    pages::instance::panel::Space,
    pictures,
    texts::texts,
    theme::{RADIUS, at_least, look},
    ui, widgets,
};

/// The space between two screenshots.
const GAP: Pixels = px(14.);
/// The space between two screenshots in a small panel.
const SMALL_GAP: Pixels = px(10.);
/// How high a picture is for its width.
const SHAPE: f32 = 0.6;
/// How high the line below a picture is.
const ABOUT: Pixels = px(36.);
/// How high the line with the name of an instance is.
const TITLE: Pixels = px(44.);
/// About how wide a screenshot in a small panel is.
const SMALL_COLUMN: f32 = 170.;
/// How high a line in a small panel is.
const SMALL_ROW: Pixels = px(126.);
/// How many pixels the copies for bigger places have.
const BIG: (u32, u32) = (1000, 600);
/// From this width on, the small copies would look blurry.
const NEEDS_BIG: Pixels = px(300.);
/// Pictures further away than this many rows are forgotten.
const NEAR: usize = 6;

impl ScreenshotsPage {
    /// Puts what's shown into lines, returning how high each one is.
    pub(super) fn arrange(&mut self, window: &Window, cx: &App) -> Vec<Size<Pixels>> {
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
        let heights = self.lines.iter().map(|line| match line {
            Line::Title(..) => at_least(TITLE),
            Line::Pictures(_) => row,
        });
        heights.map(|it| size(width, it)).collect()
    }

    /// The files of the pictures in some lines.
    fn pictures_in(&self, lines: Range<usize>) -> Vec<PathBuf> {
        let all = self.all.as_deref().unwrap_or_default();
        let lines = self.lines.get(lines).unwrap_or_default().iter();
        let indexes = lines.flat_map(|line| match line {
            Line::Title(..) => &[][..],
            Line::Pictures(pictures) => pictures,
        });
        let pictures = indexes.filter_map(|it| all.get(*it));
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
        self.pictures_in(0..self.lines.len())
    }

    /// The visible lines, loading the pictures around them.
    pub(super) fn rows(&mut self, range: Range<usize>, cx: &mut Context<Self>) -> Vec<Div> {
        // The list also asks for its first line alone to measure it, where loading what's near
        // would forget the pictures that are visible further down.
        let is_measured = range == (0..1) && self.lines.len() > 1;
        if !is_measured {
            self.load_near(&range, cx);
        }
        let lines = self.lines.get(range).unwrap_or_default().iter();
        lines
            .map(|line| match line {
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
    pub(super) fn row(&self, pictures: &[usize], cx: &Context<Self>) -> Div {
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
            .accessibility_label((texts.screenshots.choose_this)(&name_of(&path)))
            .on_change({
                let path = path.clone();
                cx.listener(move |this, on: &bool, _, cx| {
                    ui::choose_or_not(&mut this.chosen, path.clone(), *on);
                    cx.notify();
                })
            });
        let menu = screenshot_menu(("screenshot-menu", index), id, &path, cx);
        let ago = (texts.common.ago)(widgets::since(screenshot.taken_at));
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
    pub(super) fn picture(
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
                .child(widgets::note(texts(cx).common.world_broken, cx))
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
                        let shown = shown.into_iter().map(|path| dialogs::viewer::Shown {
                            title: Some(name_of(&path)),
                            source: dialogs::viewer::Source::File(path),
                        });
                        dialogs::viewer::show(shown.collect(), index, window, cx);
                    });
                }
            })
            .children(broken)
            .children(picture.map(|picture| {
                img(picture)
                    .size_full()
                    .rounded(RADIUS)
                    .object_fit(ObjectFit::Cover)
            }))
    }
}
