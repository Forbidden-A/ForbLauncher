//! The page with the time that everything was played.

use std::time::Duration;

use forb_core::{Day, Instance};
use gpui_kit::{
    base::LogicalStyledExt,
    component::{IconName, button::Button, tooltip::Tooltip},
    *,
};

use crate::{
    full_text::full_text,
    store::{Page, Store},
    texts::texts,
    theme::look,
    ui, widgets,
};

/// How many days the chart shows.
pub(super) const DAYS: usize = 30;
/// How high the chart is.
const CHART_HEIGHT: f32 = 130.;
/// The least time that a bar of full height stands for.
const LEAST_SCALE: Duration = Duration::from_mins(10);

/// How long every instance was played.
pub(crate) fn playtime(store: &Store, window: &Window, cx: &App) -> impl IntoElement {
    let texts = texts(cx);
    let instances = store.instances.most_played();
    let total: Duration = instances.iter().map(|it| it.time_played).sum();
    let longest = instances.first().map(|it| it.time_played);
    let rows = instances
        .iter()
        .enumerate()
        .map(|(index, it)| row(index, it, longest.unwrap_or_default(), cx));
    let empty = instances
        .is_empty()
        .then(|| widgets::quiet(texts.news.playtime_empty, cx));
    let days = store.forb.playtime_by_day(DAYS);
    let has_days = days.iter().any(|it| !it.1.is_zero());

    let chart = has_days.then(|| chart(&days, CHART_HEIGHT, cx));
    let left = empty.into_iter().chain(chart).collect();
    let rows = div().flex().flex_col().gap(px(4.)).children(rows);
    let body = widgets::columns(widgets::is_wide(window), left, vec![rows], cx);
    let total = widgets::worth_time(total)
        .map(|it| widgets::heading(15., (texts.common.time_played)(it)).text_color(look(cx).title));
    let support = Button::new("support")
        .icon(IconName::Heart)
        .label(texts.common.support_creators)
        .on_click(ui::open(Page::Support));
    let header = widgets::header(texts.common.playtime, cx)
        .children(total)
        .child(widgets::header_button(support, cx));
    widgets::page("playtime", header, body, cx)
}

/// A bar for each day, and the sum of them.
pub(super) fn chart(days: &[(Day, Duration)], height: f32, cx: &App) -> Div {
    let texts = texts(cx);
    // A few minutes shouldn't look like a long day.
    let most = days.iter().map(|it| it.1).max().unwrap_or_default();
    let most = most.max(LEAST_SCALE);
    let sum: Duration = days.iter().map(|it| it.1).sum();
    let bars = days.iter().enumerate().map(|(index, (day, time))| {
        let part = time.as_secs_f32() / most.as_secs_f32().max(1.);
        // A short game still shows.
        let bar = if time.is_zero() {
            2.
        } else {
            (part * height).max(5.)
        };
        let color = if time.is_zero() {
            look(cx).hairline
        } else {
            look(cx).green
        };
        let label: SharedString = format!(
            "{} · {}",
            (texts.common.day)(*day),
            (texts.common.duration)(*time)
        )
        .into();
        div()
            .id(("day", index))
            .flex_1()
            .h_full()
            .flex()
            .flex_col()
            .justify_end()
            .tooltip(move |window, cx| Tooltip::new(label.clone()).build(window, cx))
            .child(div().h(px(bar)).rounded(px(3.)).bg(color))
    });
    let edge = |day: Option<&(Day, Duration)>| {
        let day = day.map(|it| (texts.common.day)(it.0)).unwrap_or_default();
        widgets::note(day, cx)
    };
    div()
        .flex()
        .flex_col()
        .gap(px(10.))
        .child(
            widgets::row(cx)
                .justify_between()
                .child(widgets::subtitle((texts.news.last_days)(DAYS)))
                .child(widgets::note((texts.common.duration)(sum), cx)),
        )
        .child(
            div()
                .h(px(height))
                .flex()
                .flex_row_dir(cx)
                .gap(px(4.))
                .children(bars),
        )
        .child(
            widgets::row(cx)
                .justify_between()
                .child(edge(days.first()))
                .child(edge(days.last())),
        )
}

/// One instance with its time, compared to the longest.
fn row(index: usize, instance: &Instance, longest: Duration, cx: &App) -> impl IntoElement {
    let texts = texts(cx);
    let part = instance.time_played.as_secs_f32() / longest.as_secs_f32().max(1.);
    let page = Page::Instance(instance.id.clone());
    let row = widgets::row(cx).id(("playtime", index));
    widgets::pressable(row, instance.name.clone(), cx)
        .gap(px(14.))
        .px(px(8.))
        .py(px(8.))
        .cursor_pointer()
        .hover(|it| it.bg(look(cx).card))
        .on_click(ui::open(page))
        .child(widgets::instance_tile(instance, px(36.), cx))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(div().truncate().child(full_text(instance.name.clone())))
                .child(
                    widgets::row(cx).w_full().child(
                        div()
                            .h(px(6.))
                            .w(relative(part.max(0.01)))
                            .rounded_full()
                            .bg(look(cx).green),
                    ),
                ),
        )
        .child(
            widgets::note((texts.common.duration)(instance.time_played), cx)
                .w(px(90.))
                .text_end(cx),
        )
}
