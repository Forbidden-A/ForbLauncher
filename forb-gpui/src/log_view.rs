use std::{collections::VecDeque, ops::Range, time::SystemTime};

use forb_core::{GameLogEntry, GameLogLevel, InstanceId, LogFile, LogKind, PlayState};
use gpui_kit::{
    component::{
        ActiveTheme, IconName, Sizable,
        button::{Button, ButtonVariants},
        input::{Input, InputEvent, InputState},
        menu::DropdownMenu,
        switch::Switch,
    },
    prelude::FluentBuilder,
    *,
};
use jiff::{Timestamp, tz::TimeZone};

use crate::{
    full_text::full_text,
    pages::instance::panel::Space,
    store::Store,
    texts::texts,
    theme::{Look, look},
    ui, widgets,
};

/// Older lines are forgotten.
const MAX_LINES: usize = 20_000;

/// One line on the screen, which can be one of several from an entry.
struct Line {
    /// Empty except on an entry's first line.
    time: SharedString,
    level: Option<GameLogLevel>,
    thread: SharedString,
    text: SharedString,
}

/// Which lines the player wants to see.
#[derive(Default)]
struct Filter {
    /// In small letters.
    text: String,
    only_problems: bool,
}

impl Filter {
    fn is_empty(&self) -> bool {
        self.text.is_empty() && !self.only_problems
    }

    fn matches(&self, line: &Line) -> bool {
        let is_problem = line.level.is_some_and(GameLogLevel::is_problem);
        (is_problem || !self.only_problems)
            && (self.text.is_empty() || line.text.to_lowercase().contains(&self.text))
    }
}

/// The log of an instance's running game, or of its last one.
pub(crate) struct LogView {
    store: Entity<Store>,
    instance: InstanceId,
    space: Space,
    /// The game that `lines` came from.
    game: Option<u64>,
    /// The first entry that isn't in `lines`.
    next: u64,
    lines: VecDeque<Line>,
    filter: Filter,
    /// The lines that match the filter, or `None` without one or its tools.
    matches: Option<Vec<usize>>,
    search: Entity<InputState>,
    scroll: UniformListScrollHandle,
    time_zone: TimeZone,
    /// The older logs and crash reports.
    files: Vec<LogFile>,
    /// The one that's shown instead of the last game's.
    file: Option<LogFile>,
    file_changes: Option<u64>,
    _reading: Task<()>,
    _subscriptions: [Subscription; 2],
}

impl LogView {
    /// Lets the player type what to search for.
    pub(crate) fn find(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |it, cx| it.focus(window, cx));
    }

    pub(crate) fn new(
        store: &Entity<Store>,
        instance: InstanceId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(texts(cx).filter));
        let subscriptions = [
            cx.observe(store, |this, _, cx| {
                this.read(cx);
                this.find_files(cx);
            }),
            cx.subscribe(&search, |this, search, event, cx| {
                if matches!(event, InputEvent::Change) {
                    this.filter.text = ui::text_of(&search, cx).to_lowercase();
                    this.apply_filter(cx);
                }
            }),
        ];
        let mut view = Self {
            store: store.clone(),
            instance,
            space: Space::Large,
            game: None,
            next: 0,
            lines: VecDeque::new(),
            filter: Filter::default(),
            matches: None,
            search,
            scroll: UniformListScrollHandle::new(),
            time_zone: TimeZone::system(),
            files: Vec::new(),
            file: None,
            file_changes: None,
            _reading: Task::ready(()),
            _subscriptions: subscriptions,
        };
        view.read(cx);
        view.find_files(cx);
        view
    }

    pub(crate) fn set_space(&mut self, space: Space, cx: &mut Context<Self>) {
        if self.space != space {
            self.space = space;
            // Without the tools, nobody could go back to the last game.
            if space != Space::Large && self.file.is_some() {
                self.show(None, cx);
            }
            self.find_matches();
            cx.notify();
        }
    }

    /// Looks for logs again if files changed.
    fn find_files(&mut self, cx: &mut Context<Self>) {
        let store = self.store.read(cx);
        if self.file_changes == Some(store.file_changes) {
            return;
        }
        self.file_changes = Some(store.file_changes);
        let (forb, id) = (store.forb.clone(), self.instance.clone());
        let files = cx.background_spawn(async move { forb.logs(&id).await });
        cx.spawn(async move |this, cx| {
            let files = files.await.unwrap_or_default();
            let _ = this.update(cx, |this, cx| {
                this.files = files;
                cx.notify();
            });
        })
        .detach();
    }

    /// Shows a file, or the last game's log again.
    fn show(&mut self, file: Option<LogFile>, cx: &mut Context<Self>) {
        self.file.clone_from(&file);
        self.lines.clear();
        self.game = None;
        self.find_matches();
        let Some(file) = file else {
            self._reading = Task::ready(());
            self.read(cx);
            cx.notify();
            return;
        };
        let forb = self.store.read(cx).forb.clone();
        self._reading = ui::run(
            cx,
            async move { forb.read_log(&file).await },
            |this, text, cx| {
                match text {
                    Ok(text) => this.add_text(&text),
                    Err(error) => ui::show_problem(error, cx),
                }
                this.find_matches();
            },
        );
        cx.notify();
    }

    fn add_text(&mut self, text: &str) {
        let count = text.lines().count();
        for line in text.lines().skip(count.saturating_sub(MAX_LINES)) {
            self.lines.push_back(Line {
                time: SharedString::default(),
                level: GameLogLevel::problem_in(line),
                thread: SharedString::default(),
                text: widgets::log_text(line),
            });
        }
    }

    /// The menu with every log of the instance.
    fn choose_log(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let texts = texts(cx);
        let name = |file: &LogFile| {
            let ago = (texts.ago)(widgets::since(file.written_at));
            let what = match file.kind {
                LogKind::Game => file.name.clone(),
                LogKind::Crash => format!("{}: {}", texts.crash_report, file.name),
            };
            format!("{what} · {ago}")
        };
        let files: Vec<_> = self.files.iter().map(|it| (name(it), it.clone())).collect();
        let current = self.file.clone();
        let label = match &current {
            Some(file) => file.name.clone(),
            None => texts.last_game.into(),
        };
        let view = cx.weak_entity();
        Button::new("choose-log")
            .small()
            .label(label)
            .dropdown_caret(true)
            .dropdown_menu(move |menu, _, _| {
                let show = |file: Option<LogFile>| {
                    let view = view.clone();
                    move |_: &mut Window, cx: &mut App| {
                        let file = file.clone();
                        let _ = view.update(cx, |this, cx| this.show(file, cx));
                    }
                };
                let last = ui::item(texts.last_game, show(None)).checked(current.is_none());
                let menu = menu.max_h(px(360.)).scrollable(true).item(last).separator();
                files.iter().fold(menu, |menu, (name, file)| {
                    let is_shown = current.as_ref() == Some(file);
                    let item = ui::item(name.clone(), show(Some(file.clone())));
                    menu.item(item.checked(is_shown))
                })
            })
    }

    fn upload(&self, window: &mut Window, cx: &mut Context<Self>) {
        let texts = texts(cx);
        let text = self.text();
        ui::confirm(
            texts.upload_log,
            texts.upload_log_details,
            texts.upload,
            false,
            move |_, cx| {
                let text = text.clone();
                Store::global(cx).update(cx, |store, cx| {
                    store.upload(cx, move |forb| async move { forb.upload_log(&text).await });
                });
            },
            window,
            cx,
        );
    }

    fn apply_filter(&mut self, cx: &mut Context<Self>) {
        self.find_matches();
        self.scroll.scroll_to_bottom();
        cx.notify();
    }

    fn find_matches(&mut self) {
        let filters = self.space == Space::Large && !self.filter.is_empty();
        self.matches = filters.then(|| {
            let lines = self.lines.iter().enumerate();
            let matching = lines.filter(|(_, line)| self.filter.matches(line));
            matching.map(|(index, _)| index).collect()
        });
    }

    /// The line in the given row of the list.
    fn shown(&self, row: usize) -> Option<&Line> {
        match &self.matches {
            Some(matches) => self.lines.get(*matches.get(row)?),
            None => self.lines.get(row),
        }
    }

    fn shown_count(&self) -> usize {
        let matches = self.matches.as_ref();
        matches.map_or(self.lines.len(), Vec::len)
    }

    /// Everything on the screen, to copy it.
    fn text(&self) -> String {
        let mut text = String::new();
        for line in (0..self.shown_count()).filter_map(|row| self.shown(row)) {
            if !line.time.is_empty() {
                text.push_str(&format!("[{}] ", line.time));
                if let Some(level) = line.level.map(GameLogLevel::name) {
                    text.push_str(&format!("[{}/{level}] ", line.thread));
                }
            }
            text.push_str(&line.text);
            text.push('\n');
        }
        text
    }

    /// Adds what the game wrote since the last time.
    fn read(&mut self, cx: &mut Context<Self>) {
        if self.file.is_some() {
            return;
        }
        let store = self.store.read(cx);
        let running = store.games.get(&self.instance).map(|game| game.id);
        let ended = store.ended(&self.instance);
        let ended = ended.and_then(|it| it.as_ref().ok());
        let Some(game) = running.or(ended.map(|end| end.game_id)) else {
            return;
        };
        if self.game != Some(game) {
            self.game = Some(game);
            self.next = 0;
            self.lines.clear();
        }

        let entries: Vec<_> = match ended {
            Some(end) if running.is_none() => {
                let new = end.log.iter().filter(|entry| entry.number >= self.next);
                new.cloned().collect()
            }
            _ => store.forb.game_log(game, self.next),
        };
        // A notice above the log can make it smaller, even without new lines.
        if self.scroll.is_scrolled_to_end().unwrap_or(true) {
            self.scroll.scroll_to_bottom();
        }
        if entries.is_empty() {
            return;
        }

        for entry in &entries {
            self.add(entry);
        }
        while self.lines.len() > MAX_LINES {
            self.lines.pop_front();
        }
        self.find_matches();
        cx.notify();
    }

    fn add(&mut self, entry: &GameLogEntry) {
        self.next = entry.number + 1;
        let source = entry.source.as_ref();
        let level = source.map(|source| source.level);
        let thread = source
            .map(|source| SharedString::from(&source.thread))
            .unwrap_or_default();
        let time = SharedString::from(self.time(entry.time));
        for (index, text) in entry.text.lines().enumerate() {
            self.lines.push_back(Line {
                time: if index == 0 {
                    time.clone()
                } else {
                    SharedString::default()
                },
                level,
                thread: thread.clone(),
                text: widgets::log_text(text),
            });
        }
    }

    /// "14:03:27".
    fn time(&self, time: SystemTime) -> String {
        Timestamp::try_from(time)
            .map(|time| time.to_zoned_datetime(self.time_zone.clone()))
            .map(|time| time.strftime("%H:%M:%S").to_string())
            .unwrap_or_default()
    }

    fn rows(&self, range: Range<usize>, cx: &App) -> Vec<Div> {
        let look = look(cx);
        let quiet = cx.theme().muted_foreground;
        let cell = |width: f32| div().w(px(width)).flex_none().pr(px(12.)).truncate();
        let is_large = self.space == Space::Large;
        let lines = range.filter_map(|row| Some((row, self.shown(row)?)));
        lines
            .map(|(row, line)| {
                let first = !line.time.is_empty();
                let is_file = self.file.is_some();
                let color = line
                    .level
                    .map_or(quiet, |level| level_color(level, &look, quiet));
                let bad = matches!(line.level, Some(GameLogLevel::Error | GameLogLevel::Fatal));
                let level = line.level.filter(|_| first).map(GameLogLevel::name);
                let thread = first.then(|| line.thread.clone());
                div()
                    .h(widgets::LOG_LINE)
                    .flex()
                    .flex_row()
                    .whitespace_nowrap()
                    // The text of a file already says all this.
                    .when(!is_file, |it| {
                        it.child(cell(76.).text_color(quiet).child(line.time.clone()))
                            .when(is_large, |it| {
                                it.child(cell(56.).text_color(color).children(level))
                                    .child(cell(132.).text_color(quiet).children(thread))
                            })
                    })
                    .child(
                        div()
                            // Many lines have the same text.
                            .id(("log-line", row))
                            .flex_none()
                            .text_color(if bad || (is_file && line.level.is_some()) {
                                color
                            } else {
                                cx.theme().foreground
                            })
                            .child(full_text(line.text.clone())),
                    )
            })
            .collect()
    }

    /// The row that makes the list as wide as it has to be.
    fn longest(&self) -> Option<usize> {
        let length = |row: &usize| self.shown(*row).map_or(0, |line| line.text.len());
        (0..self.shown_count()).max_by_key(length)
    }

    fn tools(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let texts = texts(cx);
        widgets::row(cx)
            .flex_none()
            .gap(px(14.))
            .child(div().w(px(220.)).child(Input::new(&self.search).small()))
            .child(
                Switch::new("only-problems")
                    .small()
                    .checked(self.filter.only_problems)
                    .label(texts.only_problems)
                    .on_change(cx.listener(|this, only: &bool, _, cx| {
                        this.filter.only_problems = *only;
                        this.apply_filter(cx);
                    })),
            )
            .child(div().flex_1())
            .child(self.choose_log(cx))
            .child(
                Button::new("upload-log")
                    .ghost()
                    .small()
                    .label(texts.upload)
                    .on_click(cx.listener(|this, _, window, cx| this.upload(window, cx))),
            )
            .child(
                Button::new("copy-log")
                    .ghost()
                    .small()
                    .icon(IconName::Copy)
                    .label(texts.copy_log)
                    .on_click(cx.listener(|this, _, _, cx| {
                        ui::copy_text(this.text(), cx);
                    })),
            )
    }
}

impl Render for LogView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let texts = texts(cx);
        let page = div().size_full().flex().flex_col().gap(px(10.));
        if self.lines.is_empty() {
            let text = match self.store.read(cx).play_state(&self.instance) {
                PlayState::Ready => texts.log_empty,
                _ => texts.starting,
            };
            let is_large = self.space == Space::Large;
            let files = (is_large && !self.files.is_empty())
                .then(|| widgets::row(cx).child(self.choose_log(cx)));
            return page
                .children(files)
                .child(widgets::quiet(text, cx).pt(px(4.)));
        }

        let rows = cx.processor(|this, range, _, cx| this.rows(range, cx));
        let count = self.shown_count();
        let lines = if count == 0 {
            widgets::note(texts.no_matches, cx).into_any_element()
        } else {
            uniform_list("log", count, rows)
                .size_full()
                .with_width_from_item(self.longest())
                .with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::Unconstrained)
                .track_scroll(&self.scroll)
                .into_any_element()
        };
        if self.space != Space::Large {
            return page.child(widgets::log_text_box(cx).child(lines));
        }
        page.child(self.tools(cx))
            .child(widgets::log_box(cx).child(lines))
    }
}

fn level_color(level: GameLogLevel, look: &Look, quiet: Hsla) -> Hsla {
    match level {
        GameLogLevel::Trace | GameLogLevel::Debug | GameLogLevel::Info => quiet,
        GameLogLevel::Warn => look.warning,
        GameLogLevel::Error | GameLogLevel::Fatal => look.coral,
    }
}
