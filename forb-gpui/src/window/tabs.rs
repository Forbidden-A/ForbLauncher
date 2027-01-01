//! The bar at the top of the window, with the tabs, page buttons and window buttons.

use std::mem;

use gpui_kit::{
    assets::IconName,
    base::{LayoutDirection, LogicalStyledExt},
    component::{
        Icon, IconName as ControlIcon, Selectable, Sizable, TitleBar,
        button::{Button, ButtonVariants},
        tooltip::Tooltip,
    },
    prelude::FluentBuilder,
    *,
};

use crate::{
    store::{Page, Store},
    texts::texts,
    theme::{RADIUS, at_least, look},
    ui, widgets,
    window::load_chip::LoadChip,
};

/// How high the bar is.
pub(crate) const TOP_BAR: Pixels = px(58.);
/// The empty space below its buttons.
pub(crate) const BELOW_BUTTONS: Pixels = px(12.);
/// How high tabs and the buttons beside them are.
const BUTTON_SIZE: Pixels = px(34.);
/// The space around the buttons in a group.
const GROUP_PADDING: Pixels = px(3.);
/// The most width of a tab.
const TAB_MAX_WIDTH: Pixels = px(210.);
/// The least width of a tab, enough for the picture and a few letters.
const TAB_MIN_WIDTH: Pixels = px(110.);
/// Where tabs start on a Mac, after the window's buttons.
const AFTER_MAC_BUTTONS: Pixels = px(94.);

/// The bar with the tabs, the buttons of pages, and the player.
pub(crate) fn top_bar(
    store: &Store,
    load: &Entity<LoadChip>,
    scroll: &ScrollHandle,
    window: &Window,
    cx: &App,
) -> impl IntoElement + use<> {
    let has_buttons = cfg!(target_os = "macos") && !window.is_fullscreen();
    // The buttons are on the left in every language.
    let (left_padding, right_padding) = if has_buttons {
        (AFTER_MAC_BUTTONS, widgets::MARGIN)
    } else {
        (widgets::MARGIN, widgets::MARGIN)
    };
    let clear = transparent_black();
    let shows_load = store.settings.appearance.shows_computer_load() && widgets::is_wide(window);
    #[cfg(target_os = "linux")]
    let layout = cx
        .button_layout()
        .unwrap_or_else(WindowButtonLayout::linux_default);
    #[cfg(windows)]
    let layout = windows_layout(LayoutDirection::global(cx).is_rtl());
    #[cfg(target_os = "macos")]
    let layout = WindowButtonLayout {
        left: [None; MAX_BUTTONS_PER_SIDE],
        right: [None; MAX_BUTTONS_PER_SIDE],
    };
    let mut leading_buttons = window_buttons(layout.left, window, cx);
    let mut trailing_buttons = window_buttons(layout.right, window, cx);
    // Their sides stay the same in every language, except on Windows.
    if !cfg!(windows) && LayoutDirection::global(cx).is_rtl() {
        mem::swap(&mut leading_buttons, &mut trailing_buttons);
    }
    TitleBar::new()
        .h(TOP_BAR)
        .pl(left_padding)
        .pr(right_padding)
        .bg(clear)
        .window_controls(false)
        .child(
            // Many tabs would make the bar wider than the window if they were part of its size.
            widgets::row(cx)
                .absolute()
                .inset_0()
                .gap(px(12.))
                .children(leading_buttons)
                .child(tabs(store, scroll, cx))
                .children(shows_load.then(|| load.clone()))
                .child(pages(store, cx))
                .child(div().flex_none().occlude().child(player(store, cx)))
                .children(trailing_buttons),
        )
}

/// The buttons after everything else, with the one that closes the window at its edge.
#[cfg(windows)]
fn windows_layout(is_rtl: bool) -> WindowButtonLayout {
    let mut right = [
        Some(WindowButton::Minimize),
        Some(WindowButton::Maximize),
        Some(WindowButton::Close),
    ];
    if is_rtl {
        right.reverse();
    }
    WindowButtonLayout {
        left: [None; MAX_BUTTONS_PER_SIDE],
        right,
    }
}

/// The window's own buttons for one side, on Windows and on Linux desktops that leave them
/// to Forb.
fn window_buttons(
    buttons: [Option<WindowButton>; MAX_BUTTONS_PER_SIDE],
    window: &Window,
    cx: &App,
) -> Option<Div> {
    let is_drawn_by_forb =
        cfg!(windows) || matches!(window.window_decorations(), Decorations::Client { .. });
    if !is_drawn_by_forb {
        return None;
    }
    let texts = texts(cx);
    let supported = window.window_controls();
    let buttons = buttons.into_iter().flatten().filter_map(|kind| {
        let (id, icon, name) = match kind {
            WindowButton::Minimize if supported.minimize => (
                "minimize",
                ControlIcon::WindowMinimize,
                texts.window.minimize,
            ),
            WindowButton::Maximize if supported.maximize && window.is_maximized() => {
                ("zoom", ControlIcon::WindowRestore, texts.window.zoom)
            }
            WindowButton::Maximize if supported.maximize => {
                ("zoom", ControlIcon::WindowMaximize, texts.window.zoom)
            }
            WindowButton::Close => ("close", ControlIcon::WindowClose, texts.common.close),
            _ => return None,
        };
        let button = widgets::icon_button(id, icon, name, BUTTON_SIZE - GROUP_PADDING * 2.)
            .ghost()
            .rounded(RADIUS - GROUP_PADDING);
        // Windows does the clicks itself, and shows its layouts over the middle one.
        if cfg!(windows) {
            let area = match kind {
                WindowButton::Minimize => WindowControlArea::Min,
                WindowButton::Maximize => WindowControlArea::Max,
                WindowButton::Close => WindowControlArea::Close,
            };
            return Some(div().window_control_area(area).child(button));
        }
        let button = button.on_click(move |_, window, cx| match kind {
            WindowButton::Minimize => window.minimize_window(),
            WindowButton::Maximize => window.zoom_window(),
            WindowButton::Close => close(window, cx),
        });
        Some(div().child(button))
    });
    let buttons: Vec<_> = buttons.collect();
    let is_there = !buttons.is_empty();
    // Not a row, which would turn around in Arabic.
    is_there.then(|| group(cx).flex().items_center().children(buttons))
}

/// Closes the window like the system's own button, unless Forb has to ask first.
fn close(window: &mut Window, cx: &mut App) {
    if ui::may_close(cx) {
        window.remove_window();
    }
}

/// The box around buttons that belong together.
fn group(cx: &App) -> Div {
    div()
        .flex_none()
        .occlude()
        .gap(px(2.))
        .p(GROUP_PADDING)
        .rounded(RADIUS)
        .bg(look(cx).panel)
}

/// Scrolls to the tab of the current page.
pub(crate) fn show_current(scroll: &ScrollHandle, store: &Store, cx: &App) {
    // Home's never scrolls away.
    let index = store
        .navigation
        .tabs
        .iter()
        .position(|it| *it == store.navigation.page);
    let Some(index) = index else { return };
    let is_rtl = LayoutDirection::global(cx).is_rtl();
    scroll.scroll_to_item(if is_rtl {
        store.navigation.tabs.len() - 1 - index
    } else {
        index
    });
}

/// The row of tabs, which get narrower first and then scroll.
fn tabs(store: &Store, scroll: &ScrollHandle, cx: &App) -> impl IntoElement + use<> {
    let pages = store.navigation.tabs.iter().enumerate();
    let mut tabs: Vec<_> = pages
        .map(|(index, page)| tab(index + 1, page, store, cx).into_any_element())
        .collect();
    // A reversed row can't scroll to what's over its left edge.
    if LayoutDirection::global(cx).is_rtl() {
        tabs.reverse();
    }
    let home = tab(0, &Page::Home, store, cx);
    let home = div().flex_none().occlude().child(home);
    let tabs = div()
        .id("tabs")
        .role(Role::TabList)
        .min_w_0()
        .flex()
        .items_center()
        .gap(px(6.))
        .overflow_x_scroll()
        .track_scroll(scroll)
        // Windows moves the window instead of clicking where the title bar isn't covered.
        .occlude()
        .children(tabs);
    widgets::row(cx)
        .flex_1()
        .min_w_0()
        .gap(px(6.))
        .child(home)
        .child(tabs)
}

/// The pages that are always at the top, with their icons.
const PAGE_BUTTONS: [(Page, IconName); 5] = [
    (Page::Skins, IconName::Shirt),
    (Page::Screenshots, IconName::Image),
    (Page::Playtime, IconName::Clock),
    (Page::News, IconName::Newspaper),
    (Page::Settings, IconName::Settings),
];

/// The tab of `page`, where `index` 0 is Home's.
fn tab(index: usize, page: &Page, store: &Store, cx: &App) -> impl IntoElement + use<> {
    let look = look(cx);
    let is_current = store.navigation.page == *page;
    let (name, icon) = name_and_icon(page, store, cx);
    let dot = match page {
        Page::Instance(id) => widgets::state_color(store, id, cx).map(widgets::dot),
        _ => None,
    };

    let group = SharedString::from(format!("tab-{index}"));
    // The other ones only show it under the pointer, over the end of the name.
    let has_close = is_current && *page != Page::Home;
    let tab = widgets::row(cx)
        .id(("tab", index))
        .group(group.clone())
        .relative()
        .h(BUTTON_SIZE)
        .min_w(at_least(TAB_MIN_WIDTH) + if has_close { px(36.) } else { px(0.) })
        .max_w(at_least(TAB_MAX_WIDTH))
        .gap(px(7.))
        .ps(px(10.), cx)
        .pe(
            if has_close {
                at_least(px(30.))
            } else {
                px(14.)
            },
            cx,
        )
        .rounded(RADIUS)
        .font_weight(FontWeight::SEMIBOLD)
        .bg(if is_current { look.current } else { look.panel })
        .when(!is_current, |it| it.hover(|it| it.bg(look.card)))
        .role(Role::Tab)
        .aria_label(name.clone())
        .aria_selected(is_current)
        .tab_index(0)
        .border_1()
        .border_color(transparent_black())
        .focus_visible(|it| it.border_color(look.green))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(ui::open(page.clone()))
        .child(div().flex_none().child(icon))
        .child(div().min_w_0().truncate().child(name.clone()))
        .children(dot);
    if *page == Page::Home {
        return tab.flex_none();
    }

    let page = page.clone();
    let button = close_button(index, page.clone(), has_close, group, cx);
    tab.tooltip(move |window, cx| {
        let name = Tooltip::new(name.clone()).max_w(crate::full_text::WIDEST);
        name.build(window, cx)
    })
    .on_mouse_down(MouseButton::Middle, move |_, _, cx| close_tab(&page, cx))
    .child(button)
}

/// What a tab is called, and its picture, both empty once its instance is gone.
fn name_and_icon(page: &Page, store: &Store, cx: &App) -> (SharedString, AnyElement) {
    let texts = texts(cx);
    let icon = |icon| Icon::new(icon).with_size(px(16.)).into_any_element();
    let missing_instance = || (SharedString::default(), div().into_any_element());
    match page {
        Page::Home => (texts.common.home.into(), icon(IconName::House)),
        Page::NewInstance => (texts.common.new_instance.into(), icon(IconName::Sprout)),
        Page::Settings => (texts.common.settings.into(), icon(IconName::Settings)),
        Page::Accounts => (texts.common.accounts.into(), icon(IconName::User)),
        Page::Skins => (texts.common.skins.into(), icon(IconName::Shirt)),
        Page::Screenshots => (texts.common.screenshots.into(), icon(IconName::Image)),
        Page::News => (texts.common.news.into(), icon(IconName::Newspaper)),
        Page::Playtime => (texts.common.playtime.into(), icon(IconName::Clock)),
        Page::Updates => (texts.common.all_updates.into(), icon(IconName::Download)),
        Page::Support => (texts.common.support_creators.into(), icon(IconName::Heart)),
        Page::Server(id) => match store.instances.get(id) {
            Some(instance) => (
                (texts.common.server_of)(&instance.name).into(),
                icon(IconName::Server),
            ),
            None => missing_instance(),
        },
        Page::Instance(id) => match store.instances.get(id) {
            Some(instance) => (
                store.tab_name(instance).into(),
                widgets::instance_tile(instance, px(26.), cx).into_any_element(),
            ),
            None => missing_instance(),
        },
    }
}

/// The button at the end of a tab, which other tabs than the current one only show under the
/// pointer.
fn close_button(index: usize, page: Page, is_visible: bool, group: SharedString, cx: &App) -> Div {
    let texts = texts(cx);
    let button = Button::new(("close-tab", index))
        .xsmall()
        .border_0()
        .icon(gpui_kit::component::IconName::Close)
        .tooltip(texts.window.close_tab)
        .accessibility_label(texts.window.close_tab)
        .on_click(move |_, _, cx| close_tab(&page, cx));
    div()
        .absolute()
        .top_0()
        .h_full()
        .flex()
        .items_center()
        .inset_e(px(6.), cx)
        .when(!is_visible, |it| it.invisible())
        .group_hover(group, |it| it.visible())
        .child(button)
}

/// Closes the tab of `page` without also clicking what's behind the button.
fn close_tab(page: &Page, cx: &mut App) {
    cx.stop_propagation();
    Store::global(cx).update(cx, |store, cx| store.close(page, cx));
}

/// The buttons of the pages that are always at the top.
fn pages(store: &Store, cx: &App) -> impl IntoElement + use<> {
    let texts = texts(cx);
    let buttons = PAGE_BUTTONS.into_iter().map(|(page, icon)| {
        let name = match page {
            Page::Skins => texts.common.skins,
            Page::Screenshots => texts.common.screenshots,
            Page::Playtime => texts.common.playtime,
            Page::News => texts.common.news,
            _ => texts.common.settings,
        };
        let is_current = store.navigation.page == page;
        widgets::icon_button(name, icon, name, BUTTON_SIZE - GROUP_PADDING * 2.)
            .ghost()
            .rounded(RADIUS - GROUP_PADDING)
            .selected(is_current)
            .when(is_current, |it| it.bg(look(cx).current))
            .on_click(ui::open(page))
    });
    group(cx)
        .flex()
        .flex_row_dir(cx)
        .items_center()
        .children(buttons)
}

/// The head of the default player, or a way to sign in.
fn player(store: &Store, cx: &App) -> impl IntoElement + use<> {
    let player = store.player();
    let name: SharedString = player.map_or(texts(cx).common.sign_in.into(), |it| (&it.name).into());
    let button = Button::new("player")
        .size(BUTTON_SIZE)
        .p_0()
        .flex_none()
        .rounded(widgets::head_corner(BUTTON_SIZE))
        .tooltip(name.clone())
        .accessibility_label(name)
        .on_click(ui::open(Page::Accounts));
    match player {
        Some(player) => button
            .ghost()
            .child(widgets::player_head(player, BUTTON_SIZE, cx)),
        None => button
            .border_0()
            .bg(look(cx).panel)
            .icon(Icon::new(IconName::User).with_size(px(16.))),
    }
}
