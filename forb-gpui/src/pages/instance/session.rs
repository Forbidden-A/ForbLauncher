//! How the last game ran, or the one that's running.

use std::time::Duration;

use forb_core::{InstanceId, Session};
use gpui_kit::*;

use super::panel::Space;
use crate::{
    store::Store,
    texts::texts,
    theme::{look, text_size},
    ui, widgets,
};

/// How many bytes are a megabyte.
const MB: u64 = 1024 * 1024;
/// How high the graph is, except in an enlarged panel.
const CHART: Pixels = px(96.);
/// How big the dot of a pause is.
const DOT: Pixels = px(7.);

/// What a game took, and when it hung.
pub(crate) struct SessionView {
    store: Entity<Store>,
    id: InstanceId,
    /// The last game, once it was read.
    last: Option<Session>,
    /// `Store::file_changes` when this was read last.
    file_changes: Option<u64>,
    space: Space,
    _reading: Task<()>,
    _changed: Subscription,
}

impl SessionView {
    /// Creates the panel and reads how the last game ran.
    pub(crate) fn new(store: &Entity<Store>, id: InstanceId, cx: &mut Context<Self>) -> Self {
        let changed = cx.observe(store, |this, _, cx| {
            this.read(cx);
            cx.notify();
        });
        let mut view = Self {
            store: store.clone(),
            id,
            last: None,
            file_changes: None,
            space: Space::Narrow,
            _reading: Task::ready(()),
            _changed: changed,
        };
        view.read(cx);
        view
    }

    /// Changes how much space the panel has.
    pub(crate) fn set_space(&mut self, space: Space, cx: &mut Context<Self>) {
        if self.space != space {
            self.space = space;
            cx.notify();
        }
    }

    /// Reads the last session again if files changed, e.g., after a game.
    fn read(&mut self, cx: &mut Context<Self>) {
        let store = self.store.read(cx);
        let changes = store.file_changes;
        if self.file_changes.replace(changes) == Some(changes) {
            return;
        }
        let (forb, id) = (store.forb.clone(), self.id.clone());
        let read = async move { forb.last_session(&id).await };
        self._reading = ui::run(cx, read, |this, last, cx| match last {
            Ok(last) => this.last = last,
            Err(error) => ui::show_problem(error, cx),
        });
    }

    /// The session of the running game, if there's one.
    fn running(&self, cx: &App) -> Option<Session> {
        self.store.read(cx).forb.session(&self.id)
    }

    /// How long the game ran, or runs.
    pub(crate) fn about(&self, cx: &App) -> Option<String> {
        let length = match self.running(cx) {
            Some(running) => running.length(),
            None => self.last.as_ref()?.length(),
        };
        Some((texts(cx).common.duration)(length))
    }
}

impl Render for SessionView {
    /// Draws the numbers, the chart and the pauses, or a text if nothing was played.
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let running = self.running(cx);
        let is_running = running.is_some();
        let page = div().size_full().flex().flex_col();
        let Some(session) = running.or_else(|| self.last.clone()) else {
            return page.child(widgets::quiet(texts(cx).instance.session_empty, cx).pt(px(4.)));
        };
        let chart = if self.space == Space::Large {
            CHART * 2.
        } else {
            CHART
        };
        page.gap(px(16.))
            .child(numbers(&session, is_running, cx))
            .child(labelled_graph(&session, chart, cx))
            .child(spikes(&session, cx))
    }
}

/// What the game takes now, or took on average.
pub(crate) fn numbers(session: &Session, is_running: bool, cx: &App) -> Div {
    let texts = texts(cx);
    let sample = if is_running {
        session.samples.last().copied()
    } else {
        session.average()
    };
    let (cpu, memory) = match sample {
        Some(it) => (
            texts.share(it.cpu.into()),
            texts.gigabytes((it.memory / MB) as u32),
        ),
        None => ("–".into(), "–".into()),
    };
    let number = |value: String, name: &'static str| {
        div()
            .flex_1()
            .min_w_0()
            .child(widgets::heading(20., value).truncate())
            .child(widgets::note(name, cx))
    };
    widgets::row(cx)
        .flex_none()
        .gap(px(12.))
        .child(number(cpu, texts.instance.cpu))
        .child(number(memory, texts.common.memory))
}

/// The graph with what it shows, up to which value and how long.
fn labelled_graph(session: &Session, height: Pixels, cx: &App) -> Div {
    let texts = texts(cx);
    let line = || widgets::row(cx).justify_between();
    let above = line()
        .child(widgets::note(texts.instance.cpu_over_time, cx))
        .child(widgets::note(texts.share(most_cpu(session).into()), cx));
    let below = line()
        .child(widgets::note((texts.common.duration)(Duration::ZERO), cx))
        .child(widgets::note((texts.common.duration)(session.length()), cx));
    div()
        .flex_none()
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(above)
        .child(graph(session, height, cx))
        .child(below)
}

/// The highest use of the processor, which is the upper edge of the graph.
fn most_cpu(session: &Session) -> f32 {
    session.samples.iter().map(|it| it.cpu).fold(0.2, f32::max)
}

/// The processor over time, with a dot for every pause.
fn graph(session: &Session, height: Pixels, cx: &App) -> impl IntoElement + use<> {
    let look = look(cx);
    let (line_color, area_color, dot_color) = (look.accent, look.card.opacity(0.7), look.coral);
    let most = most_cpu(session);
    let values: Vec<_> = session.samples.iter().map(|it| it.cpu / most).collect();
    let last_sample_at = match session.samples.len() {
        0 => Duration::ZERO,
        count => session.time_of(count - 1),
    };
    let length = last_sample_at.max(session.length()).as_secs_f32().max(1.);
    let spikes = session.spikes.iter();
    let spikes: Vec<_> = spikes.map(|it| it.at().as_secs_f32() / length).collect();
    canvas(
        |_, _, _| {},
        move |bounds, (), window, _| {
            window.paint_quad(fill(bounds, area_color));
            let place = |share: f32, value: f32| {
                let x = bounds.size.width * share;
                // The dots of pauses need some space at the top.
                let room = bounds.size.height - DOT * 2.;
                bounds.origin + point(x, bounds.size.height - room * value)
            };
            let last = (values.len().max(2) - 1) as f32;
            let mut path = PathBuilder::stroke(px(1.5));
            for (index, value) in values.iter().enumerate() {
                let at = place(index as f32 / last, *value);
                if index == 0 {
                    path.move_to(at);
                } else {
                    path.line_to(at);
                }
            }
            if values.len() > 1
                && let Ok(path) = path.build()
            {
                window.paint_path(path, line_color);
            }
            for share in &spikes {
                let index = (share * last).round() as usize;
                let value = values.get(index).copied().unwrap_or(0.);
                let at = place(share.min(1.), value) - point(DOT / 2., DOT / 2.);
                let dot = Bounds::new(at, size(DOT, DOT));
                window.paint_quad(fill(dot, dot_color).corner_radii(DOT / 2.));
            }
        },
    )
    .flex_none()
    .w_full()
    .h(height)
}

/// How often the game hung, and why it did the longest time.
fn spikes(session: &Session, cx: &App) -> Div {
    let texts = texts(cx);
    let look = look(cx);
    let (color, text) = match session.longest_spike() {
        Some(longest) => {
            let took = texts.number(longest.took().as_secs_f64(), 1);
            let text = (texts.instance.spikes)(session.spikes.len(), &took, longest.cause);
            (look.coral, text)
        }
        None => (look.green, texts.instance.no_spikes.to_owned()),
    };
    widgets::row(cx)
        .flex_none()
        .items_start()
        .gap(px(10.))
        .child(widgets::dot(color).mt(px(5.)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(text_size(12.))
                .child(widgets::paragraph(text, cx)),
        )
}
