//! Menu items, messages, fields and background work that several pages share, with the dialogs in
//! a file of their own.

#[cfg(not(target_os = "macos"))]
use std::thread;
use std::{collections::HashSet, hash::Hash, path::PathBuf, rc::Rc};
#[cfg(target_os = "macos")]
use std::{io, process::Command};

use forb_core::{Account, Forb, ForbError, ForbResult, InstanceContent, InstanceId};
use gpui_kit::{
    component::{
        Icon, IconName, Sizable, WindowExt,
        button::{Button, ButtonVariants},
        input::InputState,
        menu::{DropdownMenu, PopupMenu, PopupMenuItem},
        notification::Notification,
    },
    *,
};

use crate::{
    store::{Page, Store},
    texts::texts,
    widgets,
};

pub(crate) use dialogs::{
    Risk, ask_text, ask_to_remove, ask_to_trash, choose_world, confirm, dialog_height, framed,
    show_dialog, show_dialog_if, show_tall_view, show_view,
};
pub(crate) use front::{come_to_front, hide, may_close, quit, restart, stay_in_menu_bar};

mod dialogs;
mod front;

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

/// Like `run`, for a page that needs its window afterwards, e.g., to fill fields.
pub(crate) fn run_with_window<V: 'static, T: Send + 'static>(
    window: &mut Window,
    cx: &mut Context<V>,
    work: impl Future<Output = T> + Send + 'static,
    done: impl FnOnce(&mut V, T, &mut Window, &mut Context<V>) + 'static,
) -> Task<()> {
    let work = cx.background_spawn(work);
    cx.spawn_in(window, async move |this, cx| {
        let result = work.await;
        let _ = this.update_in(cx, |this, window, cx| done(this, result, window, cx));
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

/// Like `run_command`, for something that changes the files of an instance.
pub(crate) fn run_file_command<T: Send + 'static, F>(cx: &mut App, work: impl FnOnce(Forb) -> F)
where
    F: Future<Output = ForbResult<T>> + Send + 'static,
{
    Store::global(cx).update(cx, |store, cx| store.run_file_command(cx, work));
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

/// Adds `choices` with their names to `menu`, with a check at the one that's `chosen`, where a click
/// gives one to `choose`.
pub(crate) fn choice_items<T: Clone + PartialEq + 'static, N: Into<SharedString>>(
    menu: PopupMenu,
    choices: impl IntoIterator<Item = (T, N)>,
    chosen: &T,
    choose: impl Fn(T, &mut Window, &mut App) + Clone + 'static,
) -> PopupMenu {
    choices.into_iter().fold(menu, |menu, (choice, name)| {
        let (is_chosen, choose) = (choice == *chosen, choose.clone());
        let choose = move |window: &mut Window, cx: &mut App| choose(choice.clone(), window, cx);
        menu.item(item(name, choose).checked(is_chosen))
    })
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
