//! The bar at the bottom of the window, with everything that Forb is working on.

use std::time::Duration;

use forb_core::{Task, TaskPart, TaskPhase, progress_box};
use gpui_kit::{
    assets::IconName,
    base::LogicalStyledExt,
    component::{ActiveTheme, Icon, Sizable, button::Button, progress::Progress},
    prelude::FluentBuilder,
    *,
};

use crate::{
    full_text::full_text,
    store::Store,
    texts::{Texts, texts},
    theme::{RADIUS, look, text_size},
    ui::on_store,
    widgets,
};

/// How high the bar is.
const HEIGHT: Pixels = px(60.);
/// How wide the box with the details is.
const DETAILS_WIDTH: Pixels = px(394.);
/// How high the box with flowers is.
const FLOWERS_HEIGHT: f32 = 40.;
/// How wide everything next to the flowers is.
const NOT_FLOWERS: f32 = 500.;
/// The least space that flowers are worth it for.
const LEAST_FLOWERS: f32 = 120.;
/// How many of the current files the details name.
const NAMED_FILES: usize = 3;
/// How high the line of a file is, with enough space for letters like "p".
const FILE_LINE: f32 = 18.;
/// How long the bar says that everything's done.
const DONE_TIME: Duration = Duration::from_millis(2500);
/// How often the bar looks at the tasks by itself.
const TICK: Duration = Duration::from_secs(1);

/// What Forb is downloading or installing, at the bottom of the window.
pub(crate) struct ProgressBar {
    store: Entity<Store>,
    shows_details: bool,
    /// The last files that something happened to.
    files: Vec<String>,
    /// The title of the task that was there last.
    last: Option<String>,
    /// How many tasks were done and how many failed when the bar showed up.
    before: Option<(u64, u64)>,
    /// Runs while the bar shows that everything's done.
    done: Option<gpui_kit::Task<()>>,
    /// Lets the speed go down while nothing arrives.
    ticking: Option<gpui_kit::Task<()>>,
    _changed: Subscription,
}

impl ProgressBar {
    /// A bar that's hidden until there's a task.
    pub(crate) fn new(store: &Entity<Store>, cx: &mut Context<Self>) -> Self {
        let changed = cx.observe(store, |this, store, cx| {
            let tasks = &store.read(cx).tasks;
            if let Some(first) = tasks.tasks.first() {
                this.last = Some(texts(cx).task(first));
                this.before
                    .get_or_insert((tasks.finished, tasks.unfinished));
                this.done = None;
                this.tick(cx);
                this.note_files(&store, cx);
            } else if let Some((finished, unfinished)) = this.before.take() {
                // A part of something that failed doesn't count.
                let is_done = tasks.finished > finished && tasks.unfinished == unfinished;
                this.ticking = None;
                this.shows_details = false;
                this.files.clear();
                if is_done {
                    this.show_done(cx);
                }
            }
            cx.notify();
        });
        Self {
            store: store.clone(),
            shows_details: false,
            files: Vec::new(),
            last: None,
            before: None,
            ticking: None,
            done: None,
            _changed: changed,
        }
    }

    /// Whether there's something to show.
    pub(crate) fn is_shown(&self, cx: &App) -> bool {
        self.done.is_some() || !self.store.read(cx).tasks.tasks.is_empty()
    }

    /// Remembers the current files, for the details.
    fn note_files(&mut self, store: &Entity<Store>, cx: &App) {
        let downloads = store.read(cx).forb.downloads();
        let active = downloads.active.into_iter().map(|file| file.name);
        let checking = downloads.checking.into_iter().map(|file| file.name);
        let files: Vec<_> = active.chain(checking).take(NAMED_FILES).collect();
        if !files.is_empty() {
            self.files = files;
        }
    }

    /// Looks at the tasks every second, since a download that hangs changes nothing.
    fn tick(&mut self, cx: &mut Context<Self>) {
        if self.ticking.is_some() {
            return;
        }
        self.ticking = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(TICK).await;
                let ticked = this.update(cx, |this, cx| {
                    this.store.update(cx, |store, cx| {
                        store.tasks = store.forb.tasks();
                        cx.notify();
                    });
                });
                if ticked.is_err() {
                    return;
                }
            }
        }));
    }

    /// Shows that everything's done for `DONE_TIME`.
    fn show_done(&mut self, cx: &mut Context<Self>) {
        self.done = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(DONE_TIME).await;
            let _ = this.update(cx, |this, cx| {
                this.done = None;
                cx.notify();
            });
        }));
    }

    /// The button that shows or hides the details.
    fn details_button(&self, count: usize, cx: &mut Context<Self>) -> Button {
        let texts = texts(cx);
        let icon = if self.shows_details {
            IconName::ChevronDown
        } else {
            IconName::ChevronUp
        };
        Button::new("progress-details")
            .h(px(36.))
            .px(px(12.))
            .border_0()
            .font_weight(FontWeight::SEMIBOLD)
            .label(if count > 1 {
                (texts.tasks.task_count)(count).into()
            } else {
                SharedString::from(texts.tasks.details)
            })
            .child(Icon::new(icon).with_size(px(14.)))
            .on_click(cx.listener(|this, _, _, cx| {
                this.shows_details = !this.shows_details;
                cx.notify();
            }))
    }

    /// Every task with its parts and current files.
    fn details(&self, cx: &App) -> impl IntoElement + use<> {
        let store = self.store.read(cx);
        let tasks = &store.tasks.tasks;
        let has_files = tasks
            .iter()
            .any(|it| matches!(it.phase, TaskPhase::Checking | TaskPhase::Downloading));
        // Always the same number of lines, for a box that keeps its size.
        let files = (0..NAMED_FILES).map(|index| {
            let name = self.files.get(index).cloned().unwrap_or_default();
            div()
                .flex_none()
                .h(text_size(FILE_LINE))
                .line_height(text_size(FILE_LINE))
                .truncate()
                .child(full_text(name))
        });
        let count = tasks.len();
        let tasks = tasks.iter().enumerate().map(|(index, task)| {
            task_part(index, task, store, cx).when(index + 1 < count, |it| {
                it.pb(px(14.)).border_b_1().border_color(look(cx).hairline)
            })
        });

        div()
            .id("progress-list")
            .absolute()
            .bottom(HEIGHT + px(12.))
            .inset_e(px(0.), cx)
            .w(DETAILS_WIDTH)
            .max_h(px(420.))
            .overflow_y_scroll()
            .occlude()
            .p(px(18.))
            .flex()
            .flex_col()
            .gap(px(14.))
            .rounded(RADIUS)
            .bg(cx.theme().popover)
            .border_1()
            .border_color(cx.theme().border)
            .shadow_lg()
            .children(tasks)
            .when(has_files, |it| {
                it.child(
                    div()
                        .flex_none()
                        .flex()
                        .flex_col()
                        .text_size(text_size(12.))
                        .text_left()
                        .font_family(cx.theme().mono_font_family.clone())
                        .text_color(cx.theme().muted_foreground)
                        .children(files),
                )
            })
    }
}

impl Render for ProgressBar {
    /// Draws the bar, with the details above it if they're open.
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.is_shown(cx) {
            return div();
        }
        let texts = texts(cx);
        let store = self.store.read(cx);
        let tasks = &store.tasks;
        let is_done = tasks.tasks.is_empty();
        let fraction = if is_done { Some(1.) } else { tasks.fraction() };
        let title = self.last.clone().unwrap_or_default();
        let facts = current_facts(tasks.tasks.first(), texts);
        let percent = fraction.map(|it| texts.share(it));
        let count = tasks.tasks.len();
        let details = (self.shows_details && !is_done).then(|| self.details(cx));
        let room = f32::from(widgets::content_size(window).width - widgets::MARGIN * 2.);
        let flowers = Some(room - NOT_FLOWERS).filter(|it| *it >= LEAST_FLOWERS);
        let done = fraction.unwrap_or(0.) as f32;
        let has_flowers = flowers.is_some();
        let flowers = flowers.map(|width| {
            let colors = look(cx).flower_box;
            widgets::blocks(progress_box((width, FLOWERS_HEIGHT), done, &colors))
                .flex_none()
                .w(px(width))
                .h(px(FLOWERS_HEIGHT))
        });
        let label = percent
            .clone()
            .unwrap_or_else(|| texts.common.starting.into());

        let bar = widgets::stepped(look(cx).panel, px(4.))
            .h(HEIGHT)
            .px(px(12.))
            .flex()
            .flex_row_dir(cx)
            .items_center()
            .gap(px(16.))
            .id("progress")
            .role(Role::ProgressIndicator)
            .aria_label(SharedString::from(format!("{title}: {label}")))
            .child(progress_icon(is_done, cx))
            .child(
                div()
                    .map(|it| {
                        if has_flowers {
                            it.w(px(222.)).flex_none()
                        } else {
                            it.flex_1().min_w_0()
                        }
                    })
                    .child(
                        div()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(full_text(title)),
                    )
                    .child(widgets::facts(facts, cx)),
            )
            .children(flowers)
            .child(
                div()
                    .min_w(px(48.))
                    .map(|it| {
                        // It takes what the flowers leave, so the button is at the edge.
                        if has_flowers {
                            it.flex_1()
                        } else {
                            it.flex_none()
                        }
                    })
                    .text_end(cx)
                    .children(percent.map(|it| widgets::heading(16., it).whitespace_nowrap())),
            )
            .when(!is_done, |it| {
                it.child(div().flex_none().child(self.details_button(count, cx)))
            });
        div()
            .relative()
            .flex_none()
            .mx(widgets::MARGIN)
            .mb(px(16.))
            .child(bar)
            .children(details)
    }
}

/// What the bar says about the first task, or that everything's done.
fn current_facts(task: Option<&Task>, texts: &Texts) -> Vec<String> {
    match task {
        Some(task) => {
            let speed = texts.speed(task);
            if speed.is_empty() {
                vec![texts.progress(task.phase, task.fraction())]
            } else {
                speed
            }
        }
        None => vec![texts.common.done.to_owned()],
    }
}

/// The icon at the start of the bar.
fn progress_icon(is_done: bool, cx: &App) -> Div {
    div()
        .flex_none()
        .size(px(36.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(RADIUS)
        .bg(look(cx).card)
        .child(
            Icon::new(if is_done {
                IconName::Check
            } else {
                IconName::Download
            })
            .with_size(px(16.)),
        )
}

/// A task's title, speed and one row for each of its parts.
fn task_part(index: usize, task: &Task, store: &Store, cx: &App) -> Div {
    let texts = texts(cx);
    let count = store.forb.downloads().struggling.len();
    let is_downloading = task.phase == TaskPhase::Downloading;
    let retrying = (count > 0 && is_downloading).then(|| (texts.tasks.retrying)(count));
    let percent = task.fraction().map(|it| texts.share(it));
    let parts = task.parts.iter().filter(|part| part.files_total > 0);
    let speed = texts.speed(task);
    let state = speed.is_empty().then(|| texts.common.starting.to_owned());
    let state = state.filter(|_| task.phase == TaskPhase::Starting);
    let stop = store.stopper(task).map(|stopper| {
        widgets::icon_button(
            ("stop-task", index),
            gpui_kit::component::IconName::Close,
            texts.common.cancel,
            px(30.),
        )
        .on_click(on_store(move |store, cx| store.stop_task(&stopper, cx)))
    });

    div()
        .flex_none()
        .flex()
        .flex_col()
        .gap(px(10.))
        .child(
            widgets::row(cx)
                .gap(px(10.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .truncate()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(full_text(texts.task(task))),
                        )
                        .child(widgets::facts(
                            speed.into_iter().chain(retrying).chain(state),
                            cx,
                        )),
                )
                .children(percent.map(|it| widgets::heading(14., it)))
                .children(stop),
        )
        .children(
            parts
                .enumerate()
                .map(|(index, part)| part_row(task.id, index, part, cx)),
        )
}

/// One part of a task with its own progress.
fn part_row(task: u64, index: usize, part: &TaskPart, cx: &App) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(5.))
        .child(
            widgets::row(cx)
                .justify_between()
                .text_size(text_size(12.))
                .child(texts(cx).task_part(part.kind))
                .child(
                    div()
                        .text_color(cx.theme().muted_foreground)
                        .child(format!("{} / {}", part.files_done, part.files_total)),
                ),
        )
        .child(
            Progress::new(("task-part", task as usize * 16 + index))
                .h(px(6.))
                .color(look(cx).green)
                .value(part.fraction() as f32 * 100.),
        )
}
