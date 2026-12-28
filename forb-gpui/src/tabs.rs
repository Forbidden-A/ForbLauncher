use gpui_kit::{
    assets::IconName,
    base::{LayoutDirection, LogicalStyledExt},
    component::{
        Icon, Selectable, Sizable, TitleBar,
        button::{Button, ButtonVariants},
        tooltip::Tooltip,
    },
    prelude::FluentBuilder,
    *,
};

use crate::{
    load_chip::LoadChip,
    store::{Page, Store},
    texts::texts,
    theme::{RADIUS, at_least, look},
    ui, widgets,
};

/// How high the space for the tabs is.
pub(crate) const TOP_BAR: Pixels = px(58.);
const SIDE: Pixels = px(34.);
/// The space around the buttons for pages.
const AROUND_PAGES: Pixels = px(3.);
const TAB_MAX_WIDTH: Pixels = px(210.);
/// Enough for the picture and a few letters.
const TAB_MIN_WIDTH: Pixels = px(110.);
/// Where tabs start next to the window's buttons on a Mac.
const AFTER_BUTTONS: Pixels = px(94.);

/// The open pages, the ones that are always there, and the player.
pub(crate) fn top_bar(
    store: &Store,
    load: &Entity<LoadChip>,
    scroll: &ScrollHandle,
    window: &Window,
    cx: &App,
) -> impl IntoElement + use<> {
    let has_buttons = cfg!(target_os = "macos") && !window.is_fullscreen();
    // The buttons are on the left in every language.
    let (left, right) = if has_buttons {
        (AFTER_BUTTONS, widgets::MARGIN)
    } else {
        (widgets::MARGIN, widgets::MARGIN)
    };
    let clear = transparent_black();
    let shows_load = store.settings.appearance.shows_computer_load() && widgets::is_wide(window);
    TitleBar::new()
        .h(TOP_BAR)
        .pl(left)
        .pr(right)
        .bg(clear)
        // These buttons are only on Linux, and don't ask the window by themselves.
        .on_close_window(|_, window, cx| {
            if Store::global(cx).read(cx).can_stay_in_menu_bar() {
                ui::stay_in_menu_bar(cx);
            } else {
                window.remove_window();
            }
        })
        .child(
            // Many tabs would make the bar wider than the window if they were part of its size.
            widgets::row(cx)
                .absolute()
                .inset_0()
                .gap(px(12.))
                .child(tabs(store, scroll, cx))
                .children(shows_load.then(|| load.clone()))
                .child(pages(store, cx))
                .child(div().flex_none().occlude().child(player(store, cx))),
        )
}

/// Scrolls to the tab of the current page.
pub(crate) fn show_current(scroll: &ScrollHandle, store: &Store, cx: &App) {
    // Home's never scrolls away.
    let index = store.tabs.iter().position(|it| *it == store.page);
    let Some(index) = index else { return };
    let is_rtl = LayoutDirection::global(cx).is_rtl();
    scroll.scroll_to_item(if is_rtl {
        store.tabs.len() - 1 - index
    } else {
        index
    });
}

/// Like a browser's tabs, which get narrower first and scroll then.
fn tabs(store: &Store, scroll: &ScrollHandle, cx: &App) -> impl IntoElement + use<> {
    let pages = store.tabs.iter().enumerate();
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
const ICONS: [(Page, IconName); 5] = [
    (Page::Skins, IconName::Shirt),
    (Page::Screenshots, IconName::Image),
    (Page::Playtime, IconName::Clock),
    (Page::News, IconName::Newspaper),
    (Page::Settings, IconName::Settings),
];

fn tab(index: usize, page: &Page, store: &Store, cx: &App) -> impl IntoElement + use<> {
    let texts = texts(cx);
    let look = look(cx);
    let is_current = store.page == *page;
    let icon = |icon| Icon::new(icon).with_size(px(16.)).into_any_element();
    let nothing = || (SharedString::default(), div().into_any_element());
    let (name, icon) = match page {
        Page::Home => (texts.home.into(), icon(IconName::House)),
        Page::NewInstance => (texts.new_instance.into(), icon(IconName::Sprout)),
        Page::Settings => (texts.settings.into(), icon(IconName::Settings)),
        Page::Accounts => (texts.accounts.into(), icon(IconName::User)),
        Page::Skins => (texts.skins.into(), icon(IconName::Shirt)),
        Page::Screenshots => (texts.screenshots.into(), icon(IconName::Image)),
        Page::News => (texts.news.into(), icon(IconName::Newspaper)),
        Page::Playtime => (texts.playtime.into(), icon(IconName::Clock)),
        Page::Updates => (texts.all_updates.into(), icon(IconName::Download)),
        Page::Support => (texts.support_creators.into(), icon(IconName::Heart)),
        Page::Server(id) => match store.instances.get(id) {
            Some(instance) => (
                (texts.server_of)(&instance.name).into(),
                icon(IconName::Server),
            ),
            None => nothing(),
        },
        Page::Instance(id) => match store.instances.get(id) {
            Some(instance) => (
                store.tab_name(instance).into(),
                widgets::instance_tile(instance, px(26.), cx).into_any_element(),
            ),
            None => nothing(),
        },
    };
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
        .h(SIDE)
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

    let close = {
        let page = page.clone();
        move |cx: &mut App| {
            cx.stop_propagation();
            Store::global(cx).update(cx, |store, cx| store.close(&page, cx));
        }
    };
    let middle_click = close.clone();
    let button = Button::new(("close-tab", index))
        .xsmall()
        .border_0()
        .icon(gpui_kit::component::IconName::Close)
        .accessibility_label(texts.close_tab)
        .on_click(move |_, _, cx| close(cx));
    let button = div()
        .absolute()
        .top_0()
        .h_full()
        .flex()
        .items_center()
        .inset_e(px(6.), cx)
        .when(!has_close, |it| it.invisible())
        .group_hover(group, |it| it.visible())
        .child(button);
    tab.tooltip(move |window, cx| {
        let name = Tooltip::new(name.clone()).max_w(crate::full_text::WIDEST);
        name.build(window, cx)
    })
    .on_mouse_down(MouseButton::Middle, move |_, _, cx| middle_click(cx))
    .child(button)
}

fn pages(store: &Store, cx: &App) -> impl IntoElement + use<> {
    let texts = texts(cx);
    let buttons = ICONS.into_iter().map(|(page, icon)| {
        let name = match page {
            Page::Skins => texts.skins,
            Page::Screenshots => texts.screenshots,
            Page::Playtime => texts.playtime,
            Page::News => texts.news,
            _ => texts.settings,
        };
        let is_current = store.page == page;
        widgets::icon_button(name, icon, name, SIDE - AROUND_PAGES * 2.)
            .ghost()
            .rounded(RADIUS - AROUND_PAGES)
            .selected(is_current)
            .when(is_current, |it| it.bg(look(cx).current))
            .on_click(ui::open(page))
    });
    widgets::row(cx)
        .flex_none()
        .occlude()
        .gap(px(2.))
        .p(AROUND_PAGES)
        .rounded(RADIUS)
        .bg(look(cx).panel)
        .children(buttons)
}

/// The head of the default player, or a way to sign in.
fn player(store: &Store, cx: &App) -> impl IntoElement + use<> {
    let player = store.player();
    let name: SharedString = player.map_or(texts(cx).sign_in.into(), |it| (&it.name).into());
    let button = Button::new("player")
        .size(SIDE)
        .p_0()
        .flex_none()
        .rounded(widgets::head_corner(SIDE))
        .tooltip(name.clone())
        .accessibility_label(name)
        .on_click(ui::open(Page::Accounts));
    match player {
        Some(player) => button.ghost().child(widgets::player_head(player, SIDE, cx)),
        None => button
            .border_0()
            .bg(look(cx).panel)
            .icon(Icon::new(IconName::User).with_size(px(16.))),
    }
}
