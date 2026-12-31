//! Which Forb this is.

use std::{ops::Range, sync::LazyLock};

use forb_core::Theme;
use gpui_kit::{
    component::{WindowExt, button::Button, scroll::ScrollableElement},
    *,
};

use crate::{WEBSITE, store::Store, texts::texts, ui, widgets};

/// The lines of Forb's own license, and then of everything in it.
static LICENSES: LazyLock<Vec<&str>> = LazyLock::new(|| {
    let notices = include_str!("../../../THIRD_PARTY_NOTICES.txt");
    let own = include_str!("../../../LICENSE");
    let (forb, others) = notices.split_at(notices.find("=== Icons").unwrap_or_default());
    let title = ["=== GNU General Public License ===", ""];
    let lines = forb.lines().chain(title).chain(own.lines()).chain([""]);
    lines.chain(others.lines()).collect()
});

/// Shows the dialog about Forb.
pub(crate) fn show(window: &mut Window, cx: &mut App) {
    window.open_dialog(cx, |dialog, _, cx| {
        let texts = texts(cx);
        let website = Button::new("forb-website")
            .label(texts.common.website)
            .on_click(|_, _, cx| cx.open_url(WEBSITE));
        let license = Button::new("forb-license")
            .label(texts.window.license)
            .on_click(|_, window, cx| show_license(window, cx));
        let version = format!("{} · {}", env!("CARGO_PKG_VERSION"), std::env::consts::ARCH);
        let copy = Button::new("copy-about")
            .label(texts.window.copy_about)
            .on_click(|_, _, cx| ui::copy_text(for_bug_report(cx), cx));
        let logs = Button::new("forb-logs")
            .label(texts.window.forbs_logs)
            .on_click(|_, _, cx| cx.open_with_system(&Store::forb(cx).logs_folder()));
        let update = Button::new("look-for-update")
            .label(texts.window.look_for_update)
            .on_click(|_, window, cx| {
                window.close_dialog(cx);
                Store::global(cx).update(cx, Store::look_for_forb_update_now);
            });
        ui::framed(dialog, "Forb", px(460.), cx).child(
            div()
                .flex()
                .flex_col()
                .gap(px(14.))
                .py(px(8.))
                .child(widgets::note(version, cx))
                .child(widgets::note(texts.window.free_software, cx))
                .child(
                    widgets::row(cx)
                        .flex_wrap()
                        .gap(px(8.))
                        .child(update)
                        .child(logs)
                        .child(copy)
                        .child(website)
                        .child(license),
                ),
        )
    });
}

/// What somebody who looks for a mistake needs to know first, without anything personal.
fn for_bug_report(cx: &App) -> String {
    let store = Store::global(cx).read(cx);
    let memory = forb_core::total_memory_mb()
        .map(|it| format!("{it} MB"))
        .unwrap_or_default();
    format!(
        "Forb {}\nSystem: {} {}\nMemory: {memory}\nInstances: {}\nTheme: {}",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH,
        store.instances.instances.len(),
        match &store.settings.appearance.theme {
            Some(Theme::Own(_)) => "own".to_owned(),
            theme => format!("{:?}", theme.as_ref().unwrap_or(&Theme::System)),
        },
    )
}

/// Shows Forb's license and those of everything in it.
fn show_license(window: &mut Window, cx: &mut App) {
    let scroll = UniformListScrollHandle::new();
    window.open_dialog(cx, move |dialog, window, cx| {
        let rows = |range: Range<usize>, _: &mut Window, _: &mut App| {
            LICENSES[range]
                .iter()
                .map(|line| {
                    div()
                        .h(widgets::LOG_LINE_HEIGHT)
                        .whitespace_nowrap()
                        .child(widgets::log_text(line))
                })
                .collect::<Vec<_>>()
        };
        let longest = (0..LICENSES.len()).max_by_key(|it| LICENSES[*it].chars().count());
        let lines = uniform_list("licenses", LICENSES.len(), rows)
            .size_full()
            .track_scroll(&scroll)
            .with_width_from_item(longest)
            .with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::Unconstrained);
        ui::framed(dialog, texts(cx).window.license, px(800.), cx).child(
            div().flex().flex_col().h(ui::dialog_height(window)).child(
                widgets::log_text_box(cx)
                    .relative()
                    .child(lines)
                    .vertical_scrollbar(&scroll),
            ),
        )
    });
}
