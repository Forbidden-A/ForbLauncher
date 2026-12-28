//! The icon in macOS's menu bar, with the games to start or stop.

use std::cell::RefCell;

use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use objc2::{
    AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::Retained, sel,
};
use objc2_app_kit::{
    NSAccessibility, NSApplication, NSImage, NSMenu, NSMenuItem, NSStatusBar, NSStatusItem,
    NSVariableStatusItemLength,
};
use objc2_foundation::{NSData, NSObject, NSObjectProtocol, NSSize, NSString, ns_string};

use crate::menu_bar_icon::{Line, MenuBarIcon};

/// Tells which line of the menu was clicked.
struct TargetState {
    clicked: UnboundedSender<usize>,
}

define_class!(
    // SAFETY: NSObject has no rules for subclasses, and this doesn't implement Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "ForbMenuBarTarget"]
    #[ivars = TargetState]
    struct Target;

    // SAFETY: NSObjectProtocol has no rules.
    unsafe impl NSObjectProtocol for Target {}

    impl Target {
        // SAFETY: AppKit calls it with the item that was clicked.
        #[unsafe(method(clicked:))]
        fn clicked(&self, item: &NSMenuItem) {
            let _ = self.ivars().clicked.unbounded_send(item.tag() as usize);
        }
    }
);

impl Target {
    fn new(clicked: UnboundedSender<usize>, main: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(main).set_ivars(TargetState { clicked });
        // SAFETY: It's the initializer of NSObject.
        unsafe { msg_send![super(this), init] }
    }
}

struct Shown {
    item: Retained<NSStatusItem>,
    target: Retained<Target>,
    lines: Vec<Line>,
    icon: MenuBarIcon,
}

thread_local! {
    static SHOWN: RefCell<Option<Shown>> = const { RefCell::new(None) };
}

/// Whether macOS shows the icon, which the player can forbid in the system's settings.
pub(crate) fn is_there() -> bool {
    let Some(main) = MainThreadMarker::new() else {
        return false;
    };
    // Only icons that macOS really shows are listed here.
    let listed = NSApplication::sharedApplication(main).accessibilityExtrasMenuBar();
    SHOWN.with_borrow(Option::is_some) && listed.is_some()
}

/// Shows the icon on the main thread, returning the numbers of the lines that get clicked,
/// or `None` if it's already there.
pub(crate) fn show() -> Option<UnboundedReceiver<usize>> {
    let main = MainThreadMarker::new()?;
    SHOWN.with_borrow_mut(|shown| {
        if shown.is_some() {
            return None;
        }
        let bar = NSStatusBar::systemStatusBar();
        let item = bar.statusItemWithLength(NSVariableStatusItemLength);
        if let Some(button) = item.button(main) {
            match picture(MenuBarIcon::default()) {
                Some(picture) => button.setImage(Some(&picture)),
                None => button.setTitle(ns_string!("Forb")),
            }
        }
        let (clicked, clicks) = unbounded();
        *shown = Some(Shown {
            item,
            target: Target::new(clicked, main),
            lines: Vec::new(),
            icon: MenuBarIcon::default(),
        });
        Some(clicks)
    })
}

/// Changes what the icon says about games and downloads.
pub(crate) fn set_icon(icon: MenuBarIcon) {
    let Some(main) = MainThreadMarker::new() else {
        return;
    };
    SHOWN.with_borrow_mut(|shown| {
        let Some(shown) = shown else {
            return;
        };
        if shown.icon == icon {
            return;
        }
        shown.icon = icon;
        if let (Some(button), Some(picture)) = (shown.item.button(main), picture(icon)) {
            button.setImage(Some(&picture));
        }
    });
}

/// The picture of an icon, which macOS draws black or white.
fn picture(icon: MenuBarIcon) -> Option<Retained<NSImage>> {
    let drawn = icon.draw()?;
    let data = NSData::with_bytes(&drawn.png);
    let picture = NSImage::initWithData(NSImage::alloc(), &data)?;
    picture.setSize(NSSize::new(drawn.width.into(), drawn.height.into()));
    picture.setTemplate(true);
    picture.setAccessibilityDescription(Some(ns_string!("Forb")));
    Some(picture)
}

pub(crate) fn hide() {
    let shown = SHOWN.with_borrow_mut(Option::take);
    if let Some(shown) = shown {
        NSStatusBar::systemStatusBar().removeStatusItem(&shown.item);
    }
}

/// Changes what's in the menu.
pub(crate) fn set_lines(lines: Vec<Line>) {
    let Some(main) = MainThreadMarker::new() else {
        return;
    };
    SHOWN.with_borrow_mut(|shown| {
        let Some(shown) = shown else {
            return;
        };
        if shown.lines == lines {
            return;
        }
        let menu = NSMenu::new(main);
        for (index, line) in lines.iter().enumerate() {
            let item = match line {
                Line::Separator => NSMenuItem::separatorItem(main),
                Line::Item(name) => {
                    let item = NSMenuItem::new(main);
                    item.setTitle(&NSString::from_str(name));
                    item.setTag(index as isize);
                    // SAFETY: The target has this method, and lives as long as the icon.
                    unsafe {
                        item.setTarget(Some(&shown.target));
                        item.setAction(Some(sel!(clicked:)));
                    }
                    item
                }
            };
            menu.addItem(&item);
        }
        shown.item.setMenu(Some(&menu));
        shown.lines = lines;
    });
}
