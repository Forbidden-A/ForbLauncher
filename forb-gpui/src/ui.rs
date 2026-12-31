//! Dialogs, menu items, messages and background work that several pages share.

#[cfg(not(target_os = "macos"))]
use std::thread;
use std::{collections::HashSet, hash::Hash, path::PathBuf, rc::Rc};
#[cfg(target_os = "macos")]
use std::{io, process::Command};

use forb_core::{Account, Forb, ForbError, ForbResult, InstanceContent, InstanceId, World};
use gpui_kit::{
    base::{LayoutDirection, LogicalStyledExt},
    component::{
        ActiveTheme, Disableable, Icon, IconName, Sizable, WindowExt,
        button::{Button, ButtonVariant, ButtonVariants},
        dialog::{AlertDialog, Dialog},
        input::{Input, InputState},
        menu::{DropdownMenu, PopupMenu, PopupMenuItem},
        notification::Notification,
    },
    prelude::FluentBuilder,
    *,
};

use crate::{
    full_text::full_text,
    store::{Page, Store},
    texts::texts,
    widgets,
};

/// Runs `work` in the background, then `done` with its result, cancelled by dropping the
/// task.
pub(crate) fn run<V: 'static, T: Send + 'static>(
    cx: &mut Context<V>,
    work: impl Future<Output = T> + Send + 'static,
    done: impl FnOnce(&mut V, T, &mut Context<V>) + 'static,
) -> Task<()> {
    let work = cx.background_spawn(work);
    cx.spawn(async move |this, cx| {
        let result = work.await;
        let _ = this.update(cx, |this, cx| {
            done(this, result, cx);
            cx.notify();
        });
    })
}

/// Like `run`, for something that shows a dialog or a message in the window afterwards.
pub(crate) fn run_in<T: Send + 'static>(
    window: &mut Window,
    cx: &mut App,
    work: impl Future<Output = T> + Send + 'static,
    done: impl FnOnce(T, &mut Window, &mut App) + 'static,
) {
    let work = cx.background_spawn(work);
    window
        .spawn(cx, async move |cx| {
            let result = work.await;
            let _ = cx.update(|window, cx| done(result, window, cx));
        })
        .detach();
}

/// What the player can choose in the system's file dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Wanted {
    File,
    Files,
    Folder,
    Folders,
    FileOrFolder,
    Anything,
}

/// Lets the player choose files or folders, then runs `done` with them.
pub(crate) fn choose<V: 'static>(
    wanted: Wanted,
    cx: &mut Context<V>,
    done: impl FnOnce(&mut V, Vec<PathBuf>, &mut Context<V>) + 'static,
) {
    let path_prompt = cx.prompt_for_paths(PathPromptOptions {
        files: !matches!(wanted, Wanted::Folder | Wanted::Folders),
        directories: !matches!(wanted, Wanted::File | Wanted::Files),
        multiple: matches!(wanted, Wanted::Files | Wanted::Folders | Wanted::Anything),
        prompt: None,
    });
    cx.spawn(async move |this, cx| {
        if let Ok(Ok(Some(paths))) = path_prompt.await {
            let _ = this.update(cx, |this, cx| done(this, paths, cx));
        }
    })
    .detach();
}

/// Like `choose`, for a single file or folder.
pub(crate) fn choose_one<V: 'static>(
    wanted: Wanted,
    cx: &mut Context<V>,
    done: impl FnOnce(&mut V, PathBuf, &mut Context<V>) + 'static,
) {
    choose(wanted, cx, |this, mut paths, cx| {
        if let Some(path) = paths.pop() {
            done(this, path, cx);
        }
    });
}

/// Opens a text file in the app for its type, or in the default text editor.
#[cfg(target_os = "macos")]
pub(crate) fn open_text(path: PathBuf, cx: &mut App) {
    // `open` fails for a type that no app claims, e.g., KDL.
    let open_task = cx.background_spawn(async move {
        let open = |options: &[&str]| {
            let mut command = Command::new("/usr/bin/open");
            command.args(options).arg("--").arg(&path).output()
        };
        let output = match open(&[])? {
            output if output.status.success() => return Ok(()),
            _ => open(&["-t"])?,
        };
        if output.status.success() {
            return Ok(());
        }
        let reason = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        ForbResult::Err(io::Error::other(reason).into())
    });
    cx.spawn(async move |cx| {
        if let Err(error) = open_task.await {
            cx.update(|cx| show_problem(error, cx));
        }
    })
    .detach();
}

/// Opens a text file in the app for its type.
#[cfg(not(target_os = "macos"))]
pub(crate) fn open_text(path: PathBuf, cx: &mut App) {
    cx.open_with_system(&path);
}

/// Shows what went wrong above the page.
pub(crate) fn show_problem(error: ForbError, cx: &mut App) {
    Store::global(cx).update(cx, |store, cx| {
        store.show_problem(error);
        cx.notify();
    });
}

/// Hides Forb's window and its icon in the Dock.
#[cfg(target_os = "macos")]
pub(crate) fn stay_in_menu_bar(cx: &mut App) {
    hide(cx);
    cx.set_activation_policy(ActivationPolicy::Accessory);
}

/// Shows Forb's window, and its icon in the Dock.
#[cfg(target_os = "macos")]
pub(crate) fn come_to_front(cx: &mut App) {
    // The other way around, macOS wouldn't show Forb's menus.
    cx.set_activation_policy(ActivationPolicy::Regular);
    cx.activate(true);
}

/// Hides Forb's window, which the Dock brings back.
#[cfg(target_os = "macos")]
pub(crate) fn hide(cx: &mut App) {
    cx.hide();
}

/// Closes Forb's window without quitting.
#[cfg(not(target_os = "macos"))]
pub(crate) fn stay_in_menu_bar(cx: &mut App) {
    cx.set_quit_mode(QuitMode::Explicit);
    change_windows(cx, |window| window.remove_window());
}

/// Shows Forb's window, or a new one if it was closed.
#[cfg(not(target_os = "macos"))]
pub(crate) fn come_to_front(cx: &mut App) {
    // The store can be in use until then.
    cx.defer(|cx| {
        if cx.windows().is_empty() {
            crate::open_main_window(cx);
        }
        cx.set_quit_mode(QuitMode::LastWindowClosed);
    });
    change_windows(cx, |window| window.activate_window());
}

/// Minimizes Forb's window, as other systems have no Dock to bring it back.
#[cfg(not(target_os = "macos"))]
pub(crate) fn hide(cx: &mut App) {
    change_windows(cx, |window| window.minimize_window());
}

/// Changes every window once nothing uses them anymore.
#[cfg(not(target_os = "macos"))]
fn change_windows(cx: &mut App, change: impl Fn(&mut Window) + 'static) {
    cx.defer(move |cx| {
        for window in cx.windows() {
            let _ = window.update(cx, |_, window, _| change(window));
        }
    });
}

/// Runs `work` on its own thread for as long as it takes.
#[cfg(not(target_os = "macos"))]
pub(crate) fn run_in_background(name: &str, work: impl FnOnce() + Send + 'static) {
    let started = thread::Builder::new().name(name.into()).spawn(work);
    if let Err(error) = started {
        tracing::warn!("can't start the thread '{name}': {error}");
    }
}

/// A field with one line that shows `hint` while it's empty.
pub(crate) fn line(
    text: impl Into<SharedString>,
    hint: impl Into<SharedString>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<InputState> {
    cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder(hint)
            .default_value(text)
    })
}

/// Puts the keyboard into a field.
pub(crate) fn focus(input: &Entity<InputState>, window: &mut Window, cx: &mut App) {
    input.update(cx, |input, cx| input.focus(window, cx));
}

/// What the player typed, without the spaces around it.
pub(crate) fn text_of(input: &Entity<InputState>, cx: &App) -> String {
    input.read(cx).value().trim().to_owned()
}

/// Like `text_of`, or `None` for an empty field.
pub(crate) fn typed(input: &Entity<InputState>, cx: &App) -> Option<String> {
    Some(text_of(input, cx)).filter(|it| !it.is_empty())
}

/// Runs `work` with the store after a click.
pub(crate) fn on_store<E>(
    work: impl Fn(&mut Store, &mut Context<Store>) + 'static,
) -> impl Fn(&E, &mut Window, &mut App) + 'static {
    move |_, _, cx| Store::global(cx).update(cx, |store, cx| work(store, cx))
}

/// Puts `item` into `chosen`, or takes it out.
pub(crate) fn choose_or_not<T: Eq + Hash>(chosen: &mut HashSet<T>, item: T, is_chosen: bool) {
    if is_chosen {
        chosen.insert(item);
    } else {
        chosen.remove(&item);
    }
}

/// Updates the page that `cx` is for with what the player chose.
pub(crate) fn on_choice<V, T, F>(
    cx: &Context<V>,
    work: F,
) -> impl Fn(T, &mut Window, &mut App) + Clone + use<V, T, F>
where
    V: 'static,
    F: Fn(&mut V, T, &mut Window, &mut Context<V>) + 'static,
{
    let (view, work) = (cx.weak_entity(), Rc::new(work));
    move |choice, window, cx| {
        let _ = view.update(cx, |this, cx| {
            work(this, choice, window, cx);
            cx.notify();
        });
    }
}

/// Updates the page that `cx` is for once the player agreed to something.
pub(crate) fn on_agreed<V, F>(
    cx: &Context<V>,
    work: F,
) -> impl Fn(&mut Window, &mut App) + Clone + use<V, F>
where
    V: 'static,
    F: Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
{
    let update = on_choice(cx, move |this, (), window, cx| work(this, window, cx));
    move |window, cx| update((), window, cx)
}

/// Runs `read` each time that files of instances could have changed.
pub(crate) fn on_file_changes<V: 'static>(
    store: &Entity<Store>,
    window: &mut Window,
    cx: &mut Context<V>,
    read: fn(&mut V, &mut Context<V>),
) -> [Subscription; 2] {
    let mut seen_changes = store.read(cx).file_changes;
    [
        cx.observe(store, move |this, store, cx| {
            let changes = store.read(cx).file_changes;
            if seen_changes != changes {
                seen_changes = changes;
                read(this, cx);
            }
            cx.notify();
        }),
        on_return(window, cx, read),
    ]
}

/// Runs `read` each time that the player comes back to the window, as other programs can have
/// changed files meanwhile.
pub(crate) fn on_return<V: 'static>(
    window: &mut Window,
    cx: &mut Context<V>,
    read: fn(&mut V, &mut Context<V>),
) -> Subscription {
    cx.observe_window_activation(window, move |this, window, cx| {
        if window.is_window_active() {
            read(this, cx);
        }
    })
}

/// Opens `page` after a click.
pub(crate) fn open<E>(page: Page) -> impl Fn(&E, &mut Window, &mut App) + 'static {
    on_store(move |store, cx| store.open(page.clone(), cx))
}

/// Runs `work` with core, or shows what went wrong.
pub(crate) fn run_command<F>(cx: &mut App, work: impl FnOnce(Forb) -> F)
where
    F: Future<Output = ForbResult<()>> + Send + 'static,
{
    Store::global(cx).update(cx, |store, cx| store.run_command(cx, work));
}

/// Reads what's in the instance `id`, then runs `done` with it.
pub(crate) fn with_content(
    id: &InstanceId,
    window: &mut Window,
    cx: &mut App,
    done: impl FnOnce(ForbResult<InstanceContent>, &mut Window, &mut App) + 'static,
) {
    let (forb, id) = (Store::forb(cx), id.clone());
    let content = async move { forb.instance_content(&id).await };
    run_in(window, cx, content, done);
}

/// The button that opens a menu with everything else, keeping clicks from what's behind it.
pub(crate) fn more_menu(
    id: impl Into<ElementId>,
    // What the menu is about, for screen readers.
    subject: Option<&str>,
    cx: &App,
    build: impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
) -> Div {
    let more = texts(cx).common.more;
    let name = subject.map_or(more.into(), texts(cx).window.more_for);
    let button = Button::new(id)
        .ghost()
        .xsmall()
        .icon(Icon::new(IconName::Ellipsis))
        .tooltip(more)
        .accessibility_label(name);
    // On the button itself, the menu couldn't open.
    div()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(button.dropdown_menu(build))
}

/// A menu item that runs `work` when it's clicked.
pub(crate) fn item(
    label: impl Into<SharedString>,
    work: impl Fn(&mut Window, &mut App) + 'static,
) -> PopupMenuItem {
    PopupMenuItem::new(label).on_click(move |_, window, cx| work(window, cx))
}

/// A menu item that does something with the store.
pub(crate) fn store_item(
    label: impl Into<SharedString>,
    work: impl Fn(&mut Store, &mut Context<Store>) + 'static,
) -> PopupMenuItem {
    PopupMenuItem::new(label).on_click(on_store(work))
}

/// A menu item with the head and the name of an account.
pub(crate) fn account_item(
    account: &Account,
    work: impl Fn(&mut Store, &mut Context<Store>) + 'static,
) -> PopupMenuItem {
    let (account, name) = (account.clone(), account.name.clone());
    let content = move |_: &mut Window, cx: &mut App| {
        widgets::row(cx)
            .gap(px(8.))
            .child(widgets::player_head(&account, px(20.), cx))
            .child(account.name.clone())
    };
    PopupMenuItem::element(content)
        .accessibility_label(name)
        .on_click(on_store(work))
}

/// A menu item that asks something about the instance `id` first.
pub(crate) fn asking_item(
    label: impl Into<SharedString>,
    id: &InstanceId,
    ask: fn(&InstanceId, &mut Window, &mut App),
) -> PopupMenuItem {
    let id = id.clone();
    item(label, move |window, cx| ask(&id, window, cx))
}

/// Shows a short message that something is done.
pub(crate) fn say(text: impl Into<SharedString>, cx: &mut App) {
    let text = text.into();
    // A click still has the window until its handler returns.
    cx.defer(move |cx| {
        for window in cx.windows() {
            let _ = window.update(cx, |_, window, cx| {
                window.push_notification(Notification::success(text.clone()), cx);
            });
        }
    });
}

/// Copies something to the clipboard and says so.
pub(crate) fn copy(what: ClipboardItem, cx: &mut App) {
    cx.write_to_clipboard(what);
    say(texts(cx).window.copied, cx);
}

/// Like `copy`, for text.
pub(crate) fn copy_text(text: impl Into<String>, cx: &mut App) {
    copy(ClipboardItem::new_string(text.into()), cx);
}

/// Runs `work` with core, then shows `text`, or what went wrong.
pub(crate) fn run_command_and_say<T: Send + 'static, F>(
    text: &'static str,
    work: impl FnOnce(Forb) -> F,
    cx: &mut App,
) where
    F: Future<Output = ForbResult<T>> + Send + 'static,
{
    Store::global(cx).update(cx, |store, cx| {
        store.run_command_then(cx, work, move |store, _, cx| {
            store.files_changed(cx);
            say(text, cx);
        });
    });
}

/// Saves a starter kit called `name` with `work`, which gets whether it replaces one, and
/// asks first if there's one already.
pub(crate) fn save_kit<T: Send + 'static, F>(
    name: String,
    work: impl Fn(Forb, bool) -> F + 'static,
    window: &mut Window,
    cx: &mut App,
) where
    F: Future<Output = ForbResult<T>> + Send + 'static,
{
    let save_new = work(Store::forb(cx), false);
    let save_task = cx.background_spawn(save_new);
    let handle = window.window_handle();
    cx.spawn(async move |cx| {
        let result = save_task.await;
        let _ = handle.update(cx, |_, window, cx| match result {
            Ok(_) => {
                Store::global(cx).update(cx, Store::files_changed);
                say(texts(cx).window.kit_saved, cx);
            }
            Err(ForbError::NameTaken(_)) => confirm(
                (texts(cx).window.replace_kit)(&name),
                texts(cx).window.replace_kit_details,
                texts(cx).window.replace,
                Risk::Dangerous,
                move |_, cx| {
                    run_command_and_say(texts(cx).window.kit_saved, |forb| work(forb, true), cx)
                },
                window,
                cx,
            ),
            Err(error) => show_problem(error, cx),
        });
    })
    .detach();
}

/// Whether the window may close, which hides it if Forb stays in the menu bar, and asks if
/// that would throw somebody out of a server.
pub(crate) fn may_close(cx: &mut App) -> bool {
    if Store::global(cx).read(cx).can_stay_in_menu_bar() {
        stay_in_menu_bar(cx);
        return false;
    }
    let has_servers = Store::global(cx).read(cx).has_servers();
    if has_servers {
        quit(cx);
    }
    !has_servers
}

/// Quits, after asking if that would throw somebody out of a server.
pub(crate) fn quit(cx: &mut App) {
    let texts = texts(cx);
    leave(
        texts.window.quit_server,
        texts.window.stop_and_quit,
        |cx| cx.quit(),
        cx,
    );
}

/// Starts Forb again, after asking if that would throw somebody out of a server.
pub(crate) fn restart(cx: &mut App) {
    let texts = texts(cx);
    let (title, ok_label) = (texts.window.restart_server, texts.window.stop_and_restart);
    leave(title, ok_label, |cx| cx.restart(), cx);
}

/// Runs `then`, which ends Forb, after asking if that would throw somebody out of a server.
fn leave(title: &'static str, ok_label: &'static str, then: fn(&mut App), cx: &mut App) {
    // The window or the store can be in use until then.
    cx.defer(move |cx| {
        let window = cx.windows().into_iter().next();
        let has_servers = Store::try_global(cx).is_some_and(|it| it.read(cx).has_servers());
        let Some(window) = window.filter(|_| has_servers) else {
            return then(cx);
        };
        come_to_front(cx);
        let _ = window.update(cx, |_, window, cx| {
            confirm(
                title,
                texts(cx).window.quit_server_details,
                ok_label,
                Risk::Dangerous,
                move |_, cx| {
                    let store = Store::global(cx);
                    store.update(cx, |store, cx| store.stop_servers_and(then, cx));
                },
                window,
                cx,
            );
        });
    });
}

/// Gives a dialog the corners of Forb's cards instead of round ones.
fn pixelated<D: Styled>(dialog: D, cx: &App) -> D {
    dialog
        .bg(transparent_black())
        .border_0()
        .rounded_none()
        .shadow(widgets::stepped_shadows(cx.theme().popover, widgets::STEP))
        // Keeps the content out of the corners.
        .p(px(20.))
        .gap(px(16.))
}

/// The look that every dialog has.
pub(crate) fn framed(
    dialog: Dialog,
    title: impl Into<SharedString>,
    width: Pixels,
    cx: &App,
) -> Dialog {
    pixelated(dialog, cx)
        .centered()
        .text_start(cx)
        .w(width)
        .title(title.into())
}

/// Shows `view` in a dialog.
pub(crate) fn show_view<V: Render>(
    title: &'static str,
    width: Pixels,
    view: Entity<V>,
    window: &mut Window,
    cx: &mut App,
) {
    window.open_dialog(cx, move |dialog, _, cx| {
        framed(dialog, title, width, cx).child(view.clone())
    });
}

/// How high something long can be in a dialog.
pub(crate) fn dialog_height(window: &Window) -> Pixels {
    (widgets::content_size(window).height - px(240.)).min(px(520.))
}

/// Whether something can cost the player anything, which their questions show with the colour
/// of the button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Risk {
    Harmless,
    Dangerous,
}

/// Asks the player before running `work`.
pub(crate) fn confirm(
    title: impl Into<SharedString>,
    details: impl Into<SharedString>,
    ok_label: impl Into<SharedString>,
    risk: Risk,
    work: impl Fn(&mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let (title, details, ok_label) = (title.into(), details.into(), ok_label.into());
    let work = Rc::new(work);
    window.open_alert_dialog(cx, move |dialog, _, cx| {
        let work = work.clone();
        pixelated(dialog, cx)
            .confirm()
            .centered()
            .text_start(cx)
            .title(title.clone())
            .map(|it| described(it, details.clone(), cx))
            .ok_text(ok_label.clone())
            .ok_variant(match risk {
                Risk::Dangerous => ButtonVariant::Danger,
                Risk::Harmless => ButtonVariant::Primary,
            })
            .cancel_text(texts(cx).common.cancel)
            .on_ok(move |_, window, cx| {
                work(window, cx);
                true
            })
    });
}

/// Asks before the files called `names` go to the Trash.
pub(crate) fn ask_to_trash(
    names: &[String],
    work: impl Fn(&mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let texts = texts(cx);
    let question = match names {
        [name] => (texts.common.delete_question)(name),
        _ => (texts.window.delete_files_question)(names.len()),
    };
    let details = texts.window.delete_file_details;
    confirm(
        question,
        details,
        texts.common.move_to_trash,
        Risk::Dangerous,
        work,
        window,
        cx,
    );
}

/// Asks before something called `name` is gone for good.
pub(crate) fn ask_to_remove(
    name: &str,
    work: impl Fn(&mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let texts = texts(cx);
    let question = (texts.window.remove_one_question)(name);
    let details = texts.window.remove_one_details;
    confirm(
        question,
        details,
        texts.common.remove,
        Risk::Dangerous,
        work,
        window,
        cx,
    );
}

/// Puts `text` below the title of a dialog.
fn described(dialog: AlertDialog, text: SharedString, cx: &App) -> AlertDialog {
    if LayoutDirection::global(cx).is_rtl() {
        // GPUI can't lay out several lines of it.
        dialog.description(widgets::paragraph(text, cx))
    } else {
        dialog.description(text)
    }
}

/// Asks for a line of text.
pub(crate) fn ask_text(
    title: impl Into<SharedString>,
    hint: Option<SharedString>,
    initial_text: &str,
    ok_label: impl Into<SharedString>,
    work: impl Fn(String, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let input = line(initial_text.to_owned(), "", window, cx);
    focus(&input, window, cx);
    let (shown_input, checked_input) = (input.clone(), input.clone());
    show_dialog_if(
        title,
        ok_label,
        move |cx| typed(&checked_input, cx).is_some(),
        move |_, cx| {
            let hint = hint.clone().map(|it| widgets::hint(it, cx));
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(Input::new(&shown_input))
                .children(hint)
                .into_any_element()
        },
        move |window, cx| {
            let text = typed(&input, cx);
            let has_text = text.is_some();
            if let Some(text) = text {
                work(text, window, cx);
            }
            has_text
        },
        window,
        cx,
    );
}

/// Shows a dialog with `body` that closes once `work` returns `true`.
pub(crate) fn show_dialog(
    title: impl Into<SharedString>,
    ok_label: impl Into<SharedString>,
    body: impl Fn(&mut Window, &mut App) -> AnyElement + 'static,
    work: impl Fn(&mut Window, &mut App) -> bool + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    show_dialog_if(title, ok_label, |_| true, body, work, window, cx);
}

/// Like `show_dialog`, with a main button that's greyed out until `is_ready`.
pub(crate) fn show_dialog_if(
    title: impl Into<SharedString>,
    ok_label: impl Into<SharedString>,
    is_ready: impl Fn(&App) -> bool + 'static,
    body: impl Fn(&mut Window, &mut App) -> AnyElement + 'static,
    work: impl Fn(&mut Window, &mut App) -> bool + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let (title, ok_label) = (title.into(), ok_label.into());
    let (body, work) = (Rc::new(body), Rc::new(work));
    window.open_alert_dialog(cx, move |dialog, window, cx| {
        let work = work.clone();
        let body = body(window, cx);
        let cancel = Button::new("cancel-dialog")
            .label(texts(cx).common.cancel)
            .on_click(|_, window, cx| window.close_dialog(cx));
        let work_on_click = work.clone();
        let ok_button = Button::new("confirm-dialog")
            .primary()
            .label(ok_label.clone())
            .disabled(!is_ready(cx))
            .on_click(move |_, window, cx| {
                if work_on_click(window, cx) {
                    window.close_dialog(cx);
                }
            });
        let buttons = widgets::row(cx)
            .justify_end()
            .gap(px(8.))
            .child(cancel)
            .child(ok_button);
        pixelated(dialog, cx)
            .confirm()
            .centered()
            .text_start(cx)
            .width(px(460.))
            .title(title.clone())
            .child(div().py(px(8.)).child(body))
            .footer(buttons)
            .on_ok(move |_, window, cx| work(window, cx))
    });
}

/// Asks for one of `worlds`.
pub(crate) fn choose_world(
    worlds: Vec<World>,
    work: impl Fn(String, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let work = Rc::new(work);
    let title = texts(cx).window.which_world;
    window.open_dialog(cx, move |dialog, _, cx| {
        let rows = worlds.iter().enumerate().map(|(index, world)| {
            let (work, folder) = (work.clone(), world.folder.clone());
            let name = div()
                .min_w_0()
                .truncate()
                .child(full_text(world.name.clone()));
            Button::new(("world", index))
                .w_full()
                .accessibility_label(world.name.clone())
                .child(name)
                .on_click(move |_, window, cx| {
                    work(folder.clone(), cx);
                    window.close_dialog(cx);
                })
        });
        let empty = worlds
            .is_empty()
            .then(|| widgets::note(texts(cx).common.no_worlds, cx));
        framed(dialog, title, px(460.), cx).child(
            div()
                .py(px(8.))
                .flex()
                .flex_col()
                .gap(px(6.))
                .children(rows)
                .children(empty),
        )
    });
}
