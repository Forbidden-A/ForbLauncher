//! An icon in the taskbar of Windows, with a menu.

use std::{
    cell::RefCell,
    io::{self, ErrorKind},
    num::NonZeroU32,
    rc::Rc,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        mpsc::{Receiver, Sender, channel},
    },
};

use windows::{
    Win32::{
        Foundation::{ERROR_CLASS_ALREADY_EXISTS, HWND, LPARAM, LRESULT, POINT, WPARAM},
        UI::{
            Shell::{
                NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
                NIM_SETVERSION, NIN_SELECT, NOTIFY_ICON_MESSAGE, NOTIFYICON_VERSION_4,
                NOTIFYICONDATAW, NOTIFYICONDATAW_0, Shell_NotifyIconW,
            },
            WindowsAndMessaging::{
                AppendMenuW, CreateIcon, CreatePopupMenu, CreateWindowExW, DefWindowProcW,
                DestroyIcon, DestroyMenu, DestroyWindow, DispatchMessageW, GetCursorPos,
                GetMessageW, HICON, HMENU, MF_SEPARATOR, MF_STRING, MSG, PostMessageW,
                PostQuitMessage, RegisterClassW, RegisterWindowMessageW, SetForegroundWindow,
                TPM_LAYOUTRTL, TPM_NONOTIFY, TPM_RETURNCMD, TrackPopupMenu, WINDOW_EX_STYLE,
                WM_APP, WM_CONTEXTMENU, WM_DESTROY, WM_NULL, WNDCLASSW, WS_POPUP,
            },
        },
    },
    core::{PCWSTR, w},
};

pub use crate::menu::Line;
use crate::{
    caught::caught,
    windows_error::{failed, last_error},
    windows_text::wide,
};

/// The message about something that the player did with the icon.
const USED: u32 = WM_APP + 1;
/// The message that there are changes to show.
const CHANGED: u32 = WM_APP + 2;
/// Like `NIN_SELECT`, with the keyboard.
const KEY_SELECT: u32 = NIN_SELECT | 1;
/// The side of the largest icon that Windows draws.
const LARGEST: u32 = 256;

/// What happened with the icon.
#[derive(Debug)]
pub enum Event {
    /// The icon itself was clicked, or chosen with the keyboard.
    Selected,
    /// The line with this number was clicked in the menu.
    Chosen(usize),
    /// Something didn't work, while the icon goes on.
    Failed(io::Error),
}

/// A square picture.
#[derive(Debug, Clone)]
pub struct Picture {
    side: i32,
    /// Blue, green, red and how visible it is for each pixel.
    colors: Vec<u8>,
}

impl Picture {
    /// Makes a picture from red, green, blue and how visible it is for each pixel, row by row.
    pub fn new(side: u32, mut colors: Vec<u8>) -> io::Result<Self> {
        if !(1..=LARGEST).contains(&side) || colors.len() != (side * side * 4) as usize {
            return Err(io::Error::new(
                ErrorKind::InvalidInput,
                "the picture has another size than it should",
            ));
        }
        for pixel in colors.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
        Ok(Self {
            side: side as i32,
            colors,
        })
    }
}

/// The lines of the menu, and whether they go from right to left.
#[derive(Debug, Clone, Default)]
struct Menu {
    lines: Vec<Line>,
    is_rtl: bool,
}

/// What the icon's thread has to show.
enum Change {
    Picture(Option<Picture>),
    Menu(Menu),
    Gone,
}

/// The icon's own window, as a number because any thread may post messages to it, or `None`
/// while it isn't there.
type SharedWindow = Arc<Mutex<Option<isize>>>;

/// Locks the window, even if something panicked while it had the lock.
fn lock(window: &SharedWindow) -> MutexGuard<'_, Option<isize>> {
    window.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Changes an icon from any thread.
#[derive(Debug)]
pub struct Tray {
    changes: Sender<Change>,
    window: SharedWindow,
}

/// Shows an icon on the thread that runs it.
pub struct Keeper {
    changes: Receiver<Change>,
    window: SharedWindow,
    name: String,
    picture: Option<Picture>,
    tell: Box<dyn Fn(Event) + Send>,
}

impl Tray {
    /// Makes an icon called `name` that shows once its keeper runs, whose thread calls `tell`.
    pub fn new(
        name: &str,
        picture: Option<Picture>,
        tell: impl Fn(Event) + Send + 'static,
    ) -> (Self, Keeper) {
        let (changes, wanted) = channel();
        let window = SharedWindow::default();
        let keeper = Keeper {
            changes: wanted,
            window: window.clone(),
            name: name.into(),
            picture,
            tell: Box::new(tell),
        };
        (Self { changes, window }, keeper)
    }

    /// Whether the icon is in the taskbar.
    pub fn is_there(&self) -> bool {
        lock(&self.window).is_some()
    }

    /// Shows another picture.
    pub fn set_picture(&self, picture: Option<Picture>) -> io::Result<()> {
        self.change(Change::Picture(picture))
    }

    /// Replaces the lines of the menu.
    pub fn set_menu(&self, lines: Vec<Line>, is_rtl: bool) -> io::Result<()> {
        self.change(Change::Menu(Menu { lines, is_rtl }))
    }

    /// Removes the icon, which ends its keeper.
    pub fn remove(self) -> io::Result<()> {
        self.change(Change::Gone)
    }

    /// Sends a change to the thread that keeps the icon.
    fn change(&self, change: Change) -> io::Result<()> {
        // The keeper is gone, and has said why.
        if self.changes.send(change).is_err() {
            return Ok(());
        }
        // The window can't go away as long as this has the lock.
        let window = lock(&self.window);
        let Some(number) = *window else {
            // It looks at the changes itself once it's there.
            return Ok(());
        };
        let window = Some(HWND(number as *mut _));
        // SAFETY: The message has no pointers, and every thread may post one.
        unsafe { PostMessageW(window, CHANGED, WPARAM(0), LPARAM(0)) }.map_err(failed)
    }
}

/// What the thread of an icon knows.
struct State {
    changes: Receiver<Change>,
    window: SharedWindow,
    name: String,
    picture: Option<Picture>,
    menu: Menu,
    tell: Rc<dyn Fn(Event)>,
    /// What the taskbar says after it started again, e.g., after a crash.
    taskbar_created: Option<NonZeroU32>,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

/// Gives `work` what this thread knows, which must not call the system, as that could want
/// the same again.
fn with_state<T>(work: impl FnOnce(&mut State) -> T) -> Option<T> {
    STATE.with_borrow_mut(|state| state.as_mut().map(work))
}

/// Tells the program what happened.
fn tell(event: Event) {
    if let Some(tell) = with_state(|it| it.tell.clone()) {
        tell(event);
    }
}

/// Tells about an error that the icon survives.
fn report(result: io::Result<()>) {
    if let Err(error) = result {
        tell(Event::Failed(error));
    }
}

impl Keeper {
    /// Shows the icon until it's removed, blocking.
    pub fn keep(self) -> io::Result<()> {
        if with_state(|_| ()).is_some() {
            return Err(io::Error::other("this thread already has an icon"));
        }
        let window = Window::new(self)?;
        add(window.0)?;
        window.share();
        // Whatever changed before others knew the window.
        show_changes(window.0);

        let mut message = MSG::default();
        loop {
            // SAFETY: The system only writes the message.
            match unsafe { GetMessageW(&raw mut message, None, 0, 0) }.0 {
                0 => return Ok(()),
                -1 => return Err(last_error()),
                // SAFETY: The message is one that the system just wrote, and what it returns
                // is only what `receive` did.
                _ => unsafe { DispatchMessageW(&raw const message) },
            };
        }
    }
}

/// The window that gets the messages for an icon and is never shown, destroyed on drop.
struct Window(HWND);

impl Window {
    /// Makes the hidden window that hears the clicks.
    fn new(keeper: Keeper) -> io::Result<Self> {
        let class = w!("BlackmagicTray");
        let about = WNDCLASSW {
            lpfnWndProc: Some(receive),
            lpszClassName: class,
            ..WNDCLASSW::default()
        };
        // SAFETY: The name lives as long as the program, and ends with a zero.
        if unsafe { RegisterClassW(&raw const about) } == 0 {
            let error = last_error();
            // It's still registered the second time.
            if error.raw_os_error() != Some(ERROR_CLASS_ALREADY_EXISTS.0 as i32) {
                return Err(error);
            }
        }
        // SAFETY: The name ends with a zero.
        let taskbar_created = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
        let taskbar_created = NonZeroU32::new(taskbar_created);
        let unknown = taskbar_created.is_none().then(last_error);
        STATE.set(Some(State {
            changes: keeper.changes,
            window: keeper.window,
            name: keeper.name,
            picture: keeper.picture,
            menu: Menu::default(),
            tell: Rc::new(keeper.tell),
            taskbar_created,
        }));
        report(unknown.map_or(Ok(()), Err));

        let (style, name) = (WINDOW_EX_STYLE::default(), PCWSTR::null());
        // SAFETY: The class is registered, and `receive` works without anything else.
        let window = unsafe {
            CreateWindowExW(
                style, class, name, WS_POPUP, 0, 0, 0, 0, None, None, None, None,
            )
        };
        match window {
            Ok(window) => Ok(Self(window)),
            Err(error) => {
                STATE.set(None);
                Err(failed(error))
            }
        }
    }

    /// Lets other threads post messages to it.
    fn share(&self) {
        with_state(|it| *lock(&it.window) = Some(self.0.0 as isize));
    }
}

impl Drop for Window {
    /// Closes the window.
    fn drop(&mut self) {
        // Without a state, the end of the window doesn't end the next loop of this thread.
        if let Some(state) = STATE.take() {
            *lock(&state.window) = None;
            // SAFETY: The window belongs to this thread, and is only gone already if the loop
            // ended because of that, where this fails.
            let _ = unsafe { DestroyWindow(self.0) };
        }
    }
}

/// Gets every message for the icon's `window`.
unsafe extern "system" fn receive(
    window: HWND,
    message: u32,
    wide: WPARAM,
    long: LPARAM,
) -> LRESULT {
    match caught(|| handle(window, message, long)) {
        Ok(true) => LRESULT(0),
        // SAFETY: These are the values that the system sent.
        Ok(false) => unsafe { DefWindowProcW(window, message, wide, long) },
        Err(error) => {
            // If telling is what crashes, nobody can hear it.
            let _ = caught(|| tell(Event::Failed(error)));
            LRESULT(0)
        }
    }
}

/// Reacts to a message, returning whether it was for the icon.
fn handle(window: HWND, message: u32, long: LPARAM) -> bool {
    let taskbar_created = with_state(|it| it.taskbar_created).flatten();
    match message {
        USED => match long.0 as u32 & 0xffff {
            NIN_SELECT | KEY_SELECT => tell(Event::Selected),
            WM_CONTEXTMENU => show_menu(window),
            _ => {}
        },
        CHANGED => show_changes(window),
        WM_DESTROY => {
            if with_state(|it| *lock(&it.window) = None).is_some() {
                // SAFETY: This only ends the loop of the thread that's here.
                unsafe { PostQuitMessage(0) };
            }
        }
        message if taskbar_created.is_some_and(|it| it.get() == message) => {
            // The taskbar also says it with the icon still there, e.g., on another screen.
            if let Err(error) = add(window)
                && notify(window, NIM_MODIFY).is_err()
            {
                tell(Event::Failed(error));
            }
        }
        _ => return false,
    }
    true
}

/// Shows every change that's waiting.
fn show_changes(window: HWND) {
    let changes = with_state(|it| it.changes.try_iter().collect::<Vec<_>>());
    for change in changes.into_iter().flatten() {
        match change {
            Change::Picture(picture) => {
                with_state(|it| it.picture = picture);
                report(notify(window, NIM_MODIFY));
            }
            Change::Menu(menu) => {
                with_state(|it| it.menu = menu);
            }
            Change::Gone => {
                report(notify(window, NIM_DELETE));
                // SAFETY: The window belongs to this thread.
                report(unsafe { DestroyWindow(window) }.map_err(failed));
                return;
            }
        }
    }
}

/// Puts the icon into the taskbar.
fn add(window: HWND) -> io::Result<()> {
    notify(window, NIM_ADD)?;
    notify(window, NIM_SETVERSION)
}

/// An icon of the system, destroyed on drop.
struct RawIcon(HICON);

impl RawIcon {
    /// Makes an icon from the picture.
    fn new(picture: &Picture) -> io::Result<Self> {
        let side = picture.side;
        // One bit for each pixel, in rows of whole words, which the colours make useless.
        let mask = vec![0_u8; ((side as usize).div_ceil(16) * 2) * side as usize];
        let (mask, colors) = (mask.as_ptr(), picture.colors.as_ptr());
        // SAFETY: Both pictures have as many bytes as their size needs, and get copied.
        let icon = unsafe { CreateIcon(None, side, side, 1, 32, mask, colors) };
        icon.map(Self).map_err(failed)
    }
}

impl Drop for RawIcon {
    /// Frees the icon.
    fn drop(&mut self) {
        // SAFETY: It was made by `new`, and nothing uses it afterwards, which leaves nothing to
        // do if it fails.
        let _ = unsafe { DestroyIcon(self.0) };
    }
}

/// Tells the taskbar about the icon.
fn notify(window: HWND, what: NOTIFY_ICON_MESSAGE) -> io::Result<()> {
    let known = with_state(|it| (it.name.clone(), it.picture.clone()));
    let (name, picture) = known.unwrap_or_default();
    let icon = picture.and_then(|picture| {
        RawIcon::new(&picture)
            .map_err(|error| tell(Event::Failed(error)))
            .ok()
    });
    let mut about = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: window,
        uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP,
        uCallbackMessage: USED,
        hIcon: icon.as_ref().map(|it| it.0).unwrap_or_default(),
        Anonymous: NOTIFYICONDATAW_0 {
            uVersion: NOTIFYICON_VERSION_4,
        },
        ..NOTIFYICONDATAW::default()
    };
    // The last place keeps its zero.
    let places = about.szTip.len() - 1;
    for (to, from) in about.szTip[..places].iter_mut().zip(name.encode_utf16()) {
        *to = from;
    }
    // SAFETY: The taskbar copies everything, and `icon` lives until then.
    if unsafe { Shell_NotifyIconW(what, &raw const about) }.as_bool() {
        Ok(())
    } else {
        Err(last_error())
    }
}

/// Shows the menu next to the pointer until the player chose something.
fn show_menu(window: HWND) {
    let Some(menu) = with_state(|it| it.menu.clone()) else {
        return;
    };
    match choose(window, &menu) {
        Ok(Some(line)) => tell(Event::Chosen(line)),
        Ok(None) => {}
        Err(error) => tell(Event::Failed(error)),
    }
}

/// A menu of the system, destroyed on drop.
struct RawMenu(HMENU);

impl RawMenu {
    /// Makes a menu with `lines`.
    fn new(lines: &[Line]) -> io::Result<Self> {
        // SAFETY: It gets nothing.
        let menu = Self(unsafe { CreatePopupMenu() }.map_err(failed)?);
        for (index, line) in lines.iter().enumerate() {
            let added = match line {
                // SAFETY: The menu is alive.
                Line::Separator => unsafe { AppendMenuW(menu.0, MF_SEPARATOR, 0, None) },
                Line::Item(name) => {
                    // A single & would mark a key.
                    let name = wide(name.replace('\0', "").replace('&', "&&"))?;
                    // Zero means that nothing was chosen.
                    // SAFETY: The menu is alive, and the system copies the text, which ends
                    // with a zero.
                    unsafe { AppendMenuW(menu.0, MF_STRING, index + 1, &name) }
                }
            };
            report(added.map_err(failed));
        }
        Ok(menu)
    }
}

impl Drop for RawMenu {
    /// Frees the menu.
    fn drop(&mut self) {
        // SAFETY: It was made by `new`, and nothing uses it afterwards, which leaves nothing to
        // do if it fails.
        let _ = unsafe { DestroyMenu(self.0) };
    }
}

/// Shows the menu at the pointer, returning the line that was clicked.
fn choose(window: HWND, menu: &Menu) -> io::Result<Option<usize>> {
    let mut how = TPM_RETURNCMD | TPM_NONOTIFY;
    if menu.is_rtl {
        how |= TPM_LAYOUTRTL;
    }
    let menu = RawMenu::new(&menu.lines)?;
    let mut pointer = POINT::default();
    // SAFETY: The system only writes the place.
    report(unsafe { GetCursorPos(&raw mut pointer) }.map_err(failed));
    // Without this and the message below, a click elsewhere wouldn't close the menu.
    // SAFETY: The window belongs to this thread, and Windows may refuse this at any time.
    let _ = unsafe { SetForegroundWindow(window) };
    // SAFETY: The menu lives until something was chosen, and the window until its loop ends.
    let chosen = unsafe { TrackPopupMenu(menu.0, how, pointer.x, pointer.y, None, window, None) };
    // SAFETY: The message has no pointers.
    let posted = unsafe { PostMessageW(Some(window), WM_NULL, WPARAM(0), LPARAM(0)) };
    report(posted.map_err(failed));
    // It's zero without a choice, but also after an error, which can't be told apart.
    let chosen = usize::try_from(chosen.0).ok();
    Ok(chosen.and_then(|it| it.checked_sub(1)))
}

#[cfg(test)]
mod test_tray {
    use std::{
        sync::mpsc::{TryRecvError, channel},
        thread,
        time::Duration,
    };

    use super::{HWND, LPARAM, Line, Picture, PostMessageW, Tray, USED, WM_CONTEXTMENU, WPARAM};

    #[test]
    fn pictures_need_their_size() {
        assert!(Picture::new(2, vec![1; 16]).is_ok());
        for (side, bytes) in [(0, 0), (2, 15), (257, 257 * 257 * 4), (u32::MAX, 4)] {
            assert!(Picture::new(side, vec![0; bytes]).is_err(), "{side}");
        }
        assert_eq!(
            Picture::new(1, vec![1, 2, 3, 4]).unwrap().colors,
            [3, 2, 1, 4]
        );
    }

    #[test]
    fn an_icon_without_a_keeper_ignores_changes() {
        let (tray, keeper) = Tray::new("Test", None, |_| {});
        drop(keeper);
        tray.set_menu(vec![Line::Separator], false).unwrap();
        assert!(!tray.is_there());
        tray.remove().unwrap();
    }

    /// Needs a taskbar, which computers for tests may not have.
    #[test]
    #[ignore = "shows an icon"]
    fn an_icon_survives_crashes_and_goes_away() {
        let picture = || Picture::new(16, vec![255; 16 * 16 * 4]).unwrap();
        let (send, events) = channel();
        let (tray, keeper) = Tray::new(&"long 🌍 ".repeat(100), Some(picture()), move |event| {
            send.send(format!("{event:?}")).unwrap();
            assert!(!matches!(event, super::Event::Selected), "a crash");
        });
        let keeper = thread::spawn(|| keeper.keep());
        while !tray.is_there() {
            assert!(!keeper.is_finished(), "{:?}", keeper.join());
            thread::sleep(Duration::from_millis(10));
        }
        tray.set_picture(None).unwrap();
        tray.set_picture(Some(picture())).unwrap();
        let window = Some(HWND(super::lock(&tray.window).unwrap() as *mut _));
        // SAFETY: The message has no pointers.
        unsafe { PostMessageW(window, USED, WPARAM(0), LPARAM(super::NIN_SELECT as isize)) }
            .unwrap();
        let next = || events.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(next(), "Selected");
        assert!(next().starts_with("Failed"));
        assert!(tray.is_there());
        assert_ne!(USED, WM_CONTEXTMENU);
        let window = tray.window.clone();
        tray.remove().unwrap();
        keeper.join().unwrap().unwrap();
        assert!(super::lock(&window).is_none());
        assert_eq!(events.try_recv(), Err(TryRecvError::Disconnected));
    }
}
