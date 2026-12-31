//! Forb's entry point, with its shortcuts, menus, log and window.

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
#![forbid(unsafe_code)]

use std::{env, io, panic, path::PathBuf, sync::Arc};

use forb_core::{Dir, Forb, ForbError, ForbResult, LastWindow};
use futures::{
    StreamExt,
    channel::mpsc::{self, UnboundedReceiver},
};
use gpui_kit::{
    component::{TitleBar, input},
    *,
};
use http_client::Url;
use tracing::{error, info, warn};
use tracing_subscriber::{EnvFilter, fmt, layer::SubscriberExt, util::SubscriberInitExt};

mod about;
mod added_packs;
mod bad_mod;
mod browser;
mod collection;
mod copy_dialog;
mod export_dialog;
mod failed_window;
mod from_website;
mod full_text;
mod give_packs;
mod http;
mod icons;
mod load_chip;
mod log_view;
#[cfg(target_os = "macos")]
mod menu_bar;
mod menu_bar_icon;
mod missing;
mod mod_about;
mod names;
mod notify;
mod pages;
mod palettes;
mod pictures;
mod progress_bar;
mod reimport;
mod sections;
mod settings_form;
#[cfg(not(target_os = "macos"))]
mod single;
mod store;
mod suggestions;
mod tabs;
mod texts;
mod theme;
#[cfg(target_os = "linux")]
mod tray;
#[cfg(windows)]
mod tray_windows;
mod ui;
mod updates;
mod version_dialog;
mod versions;
mod viewer;
mod website_text;
mod widgets;
mod window;

use failed_window::FailedWindow;
use http::Pictures;
use icons::Icons;
use store::Store;
use texts::texts;
use window::MainWindow;

/// What systems know Forb by.
const APP_ID: &str = "io.github.forbidden-a.forb";
/// The smallest size that the window can have.
const LEAST_SIZE: Size<Pixels> = size(px(760.), px(520.));
/// The environment variable that changes what gets into the log.
const LOG_VARIABLE: &str = "FORB_LOG";
/// The default logging levels.
const DEFAULT_LOG_LEVELS: &str = "info,gpui=warn";

actions!(
    forb,
    [
        Quit,
        NewInstance,
        OpenSettings,
        CloseTab,
        OpenClosedTab,
        NextTab,
        PreviousTab,
        GoBack,
        PageBefore,
        Find,
        Play,
        Minimize,
        Zoom,
        Hide,
        HideOthers,
        ShowOthers,
        About,
        OpenWebsite,
    ]
);

/// Shows the tab at a place in the row, where Home is 0.
#[derive(Clone, PartialEq, Action)]
#[action(namespace = forb, no_json)]
struct ShowTab(usize);

/// Forb's page on GitHub.
pub(crate) const WEBSITE: &str = "https://github.com/Forbidden-A/ForbLauncher";

/// Starts Forb, or hands its files to one that's already running.
fn main() {
    #[cfg(windows)]
    forb_core::run_as_helper();
    let arguments: Vec<_> = env::args_os().skip(1).map(PathBuf::from).collect();
    // On macOS, the system itself gives the files to the Forb that's already running.
    #[cfg(not(target_os = "macos"))]
    if single::hand_over(&arguments) {
        return;
    }
    start_log();
    let (file_sender, file_receiver) = mpsc::unbounded();
    #[cfg(not(target_os = "macos"))]
    let handed_over_sender = file_sender.clone();
    if !arguments.is_empty() {
        let _ = file_sender.unbounded_send(arguments);
    }
    let app = application()
        .with_assets(Icons)
        .with_quit_mode(QuitMode::LastWindowClosed);
    // macOS sends the files that Forb should open as addresses.
    app.on_open_urls(move |addresses| {
        let _ = file_sender.unbounded_send(files_at(&addresses));
    });
    app.on_reopen(ui::come_to_front);
    app.run(move |cx| {
        set_up(cx);
        bind_keys(cx);
        listen_to_actions(cx);
        match open_forb() {
            Ok(forb) => {
                #[cfg(not(target_os = "macos"))]
                single::listen(handed_over_sender);
                show_forb(forb, file_receiver, cx);
            }
            Err(error) => open_failed_window(error, cx),
        }
        set_menus(cx);
        // The program inside of an AppImage is gone after quitting.
        #[cfg(target_os = "linux")]
        if let Some(app) = forb_core::app() {
            cx.set_restart_path(app);
        }
        cx.activate(true);
    });
}

/// The files behind addresses like "file:///Users/me/pack.mrpack".
fn files_at(addresses: &[String]) -> Vec<PathBuf> {
    let addresses = addresses.iter().filter_map(|it| Url::parse(it).ok());
    addresses.filter_map(|it| it.to_file_path().ok()).collect()
}

/// Prepares the window library, the theme and the language.
fn set_up(cx: &mut App) {
    init(cx);
    theme::init(cx);
    texts::set_language(texts::system_language(), cx);

    #[cfg(windows)]
    {
        cx.set_app_identity(APP_ID, "Forb");
        notify::listen(cx);
    }
}

/// Binds the shortcuts of the whole window.
fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        key("cmd-q", "ctrl-q", Quit),
        key("cmd-n", "ctrl-n", NewInstance),
        key("cmd-,", "ctrl-,", OpenSettings),
        key("cmd-w", "ctrl-w", CloseTab),
        key("cmd-shift-t", "ctrl-shift-t", OpenClosedTab),
        key("ctrl-tab", "ctrl-tab", NextTab),
        key("ctrl-shift-tab", "ctrl-shift-tab", PreviousTab),
        key("cmd-f", "ctrl-f", Find),
        key("cmd-[", "alt-left", PageBefore),
        KeyBinding::new("enter", Play, Some(window::CONTEXT)),
        go_back(),
    ]);
    cx.bind_keys([
        key("cmd-1", "ctrl-1", ShowTab(0)),
        key("cmd-2", "ctrl-2", ShowTab(1)),
        key("cmd-3", "ctrl-3", ShowTab(2)),
        key("cmd-4", "ctrl-4", ShowTab(3)),
        key("cmd-5", "ctrl-5", ShowTab(4)),
        key("cmd-6", "ctrl-6", ShowTab(5)),
        key("cmd-7", "ctrl-7", ShowTab(6)),
        key("cmd-8", "ctrl-8", ShowTab(7)),
        // Like in browsers, this is always the last one.
        key("cmd-9", "ctrl-9", ShowTab(usize::MAX)),
    ]);
    #[cfg(target_os = "macos")]
    cx.bind_keys([
        KeyBinding::new("cmd-m", Minimize, None),
        KeyBinding::new("cmd-h", Hide, None),
        KeyBinding::new("alt-cmd-h", HideOthers, None),
    ]);
}

/// Runs the actions that work without Forb's window, e.g., from the menu bar.
fn listen_to_actions(cx: &mut App) {
    cx.on_action(|_: &Quit, cx| ui::quit(cx));
    cx.on_action(|_: &OpenWebsite, cx| cx.open_url(WEBSITE));
    #[cfg(target_os = "macos")]
    {
        cx.on_action(|_: &Hide, cx| cx.hide());
        cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
        cx.on_action(|_: &ShowOthers, cx| cx.unhide_other_apps());
    }
}

/// Opens Forb's window, and every file that arrives in `file_receiver`.
fn show_forb(forb: Forb, mut file_receiver: UnboundedReceiver<Vec<PathBuf>>, cx: &mut App) {
    cx.set_http_client(Arc::new(Pictures(forb.clone())));
    Store::start(forb, cx);
    open_main_window(cx);
    cx.spawn(async move |cx| {
        while let Some(paths) = file_receiver.next().await {
            cx.update(|cx| {
                ui::come_to_front(cx);
                Store::global(cx).update(cx, |store, cx| store.open_files(paths, cx));
            });
        }
    })
    .detach();
}

/// Opens a window that says why Forb can't start.
fn open_failed_window(error: ForbError, cx: &mut App) {
    open_window(window_options(&LastWindow::default(), cx), cx, |_, cx| {
        cx.new(|_| FailedWindow { error })
    })
    .detach_and_log_err(cx);
}

/// Opens Forb's window where it was last.
pub(crate) fn open_main_window(cx: &mut App) {
    let last_window = Store::global(cx).read(cx).navigation.last_window.clone();
    open_window(window_options(&last_window, cx), cx, |window, cx| {
        cx.new(|cx| MainWindow::new(window, cx))
    })
    .detach_and_log_err(cx);
}

/// Starts logging to a file and the terminal, including panics.
fn start_log() {
    let filter = EnvFilter::try_from_env(LOG_VARIABLE);
    let filter = filter.unwrap_or_else(|_| EnvFilter::new(DEFAULT_LOG_LEVELS));
    let log_file = Dir::installed().and_then(|it| it.start_log());
    let (log_file, log_error) = match log_file {
        Ok(log_file) => (Some(Arc::new(log_file)), None),
        Err(error) => (None, Some(error)),
    };
    tracing_subscriber::registry()
        .with(filter)
        .with(fmt::layer().with_writer(io::stderr))
        .with(log_file.map(|it| fmt::layer().with_ansi(false).with_writer(it)))
        .init();
    if let Some(log_error) = log_error {
        warn!("can't write a log file: {log_error}");
    }

    let default_hook = panic::take_hook();
    panic::set_hook(Box::new(move |panic| {
        error!("bug in Forb: {panic}");
        default_hook(panic);
    }));
    let (version, os) = (env!("CARGO_PKG_VERSION"), env::consts::OS);
    info!("starting Forb {version} on {os}");
}

/// Starts core with the folder where Forb's files are.
fn open_forb() -> ForbResult<Forb> {
    Forb::new(Dir::installed()?)
}

/// A shortcut for `action`, `mac` on macOS and `other` elsewhere.
fn key<A: Action>(mac: &'static str, other: &'static str, action: A) -> KeyBinding {
    let key = if cfg!(target_os = "macos") {
        mac
    } else {
        other
    };
    KeyBinding::new(key, action, None)
}

/// Escape for the page, which comes after everything in front of it only with a context.
fn go_back() -> KeyBinding {
    KeyBinding::new("escape", GoBack, Some(window::CONTEXT))
}

/// The options for Forb's window.
fn window_options(last: &LastWindow, cx: &App) -> WindowOptions {
    let (window_bounds, display_id) = window_place(last, cx);
    WindowOptions {
        window_bounds: Some(window_bounds),
        display_id,
        window_min_size: Some(LEAST_SIZE),
        app_id: Some(APP_ID.into()),
        #[cfg(target_os = "linux")]
        icon: image::load_from_memory(include_bytes!("../assets/Forb.iconset/icon_128x128.png"))
            .ok()
            .map(|it| Arc::new(it.into_rgba8())),
        window_background: WindowBackgroundAppearance::Opaque,
        titlebar: Some(TitlebarOptions {
            title: Some("Forb".into()),
            traffic_light_position: Some(point(px(20.), px(24.))),
            ..TitleBar::title_bar_options()
        }),
        ..TitleBar::window_options()
    }
}

/// Where the window was last, or the middle of the main screen if that place is gone.
fn window_place(last: &LastWindow, cx: &App) -> (WindowBounds, Option<DisplayId>) {
    let default_size = size(px(1280.), px(800.));
    let Some(place) = &last.place else {
        return (
            WindowBounds::Windowed(Bounds::centered(None, default_size, cx)),
            None,
        );
    };
    let last_bounds = Bounds::new(
        point(px(place.x), px(place.y)),
        size(px(place.width), px(place.height)).max(&LEAST_SIZE),
    );
    let screen = cx.displays().into_iter().find(|screen| {
        let name = screen.uuid().ok().map(|it| it.to_string());
        (place.screen.is_none() || name == place.screen)
            && screen.bounds().contains(&last_bounds.center())
    });
    let (bounds, screen_id) = match screen {
        Some(screen) => (last_bounds, Some(screen.id())),
        None => (Bounds::centered(None, default_size, cx), None),
    };
    if place.is_maximized {
        (WindowBounds::Maximized(bounds), screen_id)
    } else {
        (WindowBounds::Windowed(bounds), screen_id)
    }
}

/// Sets the menu bar in the current language.
pub(crate) fn set_menus(cx: &mut App) {
    let texts = texts(cx);
    let mut forb_menu = vec![
        MenuItem::action(texts.common.about_forb, About),
        MenuItem::separator(),
        MenuItem::action(texts.common.settings, OpenSettings),
        MenuItem::separator(),
    ];
    if cfg!(target_os = "macos") {
        forb_menu.extend([
            MenuItem::action(texts.window.hide_forb, Hide),
            MenuItem::action(texts.window.hide_others, HideOthers),
            MenuItem::action(texts.window.show_others, ShowOthers),
            MenuItem::separator(),
        ]);
    }
    forb_menu.push(MenuItem::action(texts.common.quit, Quit));
    cx.set_menus([
        Menu::new("Forb").items(forb_menu),
        Menu::new(texts.common.home).items([
            MenuItem::action(texts.common.new_instance, NewInstance),
            MenuItem::action(texts.window.close_tab, CloseTab),
        ]),
        Menu::new(texts.common.edit).items([
            MenuItem::os_action(texts.common.undo, input::Undo, OsAction::Undo),
            MenuItem::os_action(texts.window.redo, input::Redo, OsAction::Redo),
            MenuItem::separator(),
            MenuItem::os_action(texts.window.cut, input::Cut, OsAction::Cut),
            MenuItem::os_action(texts.window.copy, input::Copy, OsAction::Copy),
            MenuItem::os_action(texts.window.paste, input::Paste, OsAction::Paste),
            MenuItem::separator(),
            MenuItem::os_action(
                texts.window.select_all,
                input::SelectAll,
                OsAction::SelectAll,
            ),
            MenuItem::separator(),
            MenuItem::action(texts.common.search, Find),
        ]),
        Menu::new(texts.common.window).items([
            MenuItem::action(texts.window.minimize, Minimize),
            MenuItem::action(texts.window.zoom, Zoom),
            MenuItem::separator(),
            MenuItem::action(texts.common.make_small, PageBefore),
            MenuItem::action(texts.window.next_tab, NextTab),
            MenuItem::action(texts.window.previous_tab, PreviousTab),
        ]),
        Menu::new(texts.window.help).items([MenuItem::action(texts.common.website, OpenWebsite)]),
    ]);
}

#[cfg(test)]
mod test_keys {
    use gpui_kit::{KeyBinding, KeyContext, Keymap, Keystroke, actions};

    use super::{GoBack, go_back, window};

    actions!(test_keys, [CloseMenu]);

    #[test]
    fn escape_closes_a_menu_before_the_page_goes_back() {
        // Forb's keys come after those of the components.
        let menu = KeyBinding::new("escape", CloseMenu, Some("PopupMenu"));
        let keys = Keymap::new(vec![menu, go_back()]);
        let contexts = [window::CONTEXT, "PopupMenu"].map(|it| KeyContext::parse(it).unwrap());
        let escape = [Keystroke::parse("escape").unwrap()];
        let first = |contexts| {
            let (found, _) = keys.bindings_for_input(&escape, contexts);
            found[0].action().boxed_clone()
        };
        assert!(first(&contexts).partial_eq(&CloseMenu));
        assert!(first(&contexts[..1]).partial_eq(&GoBack));
    }
}
