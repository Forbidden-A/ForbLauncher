//! An icon in macOS's menu bar, with a menu.

use std::io::{self, ErrorKind};

use objc2::{
    AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::Retained, sel,
};
use objc2_app_kit::{
    NSAccessibility, NSApplication, NSImage, NSMenu, NSMenuItem, NSStatusBar, NSStatusBarButton,
    NSStatusItem, NSVariableStatusItemLength,
};
use objc2_foundation::{NSData, NSObject, NSObjectProtocol, NSSize, NSString};

use crate::caught::caught;
pub use crate::menu::Line;

/// What the target of the menu calls.
struct TargetState {
    clicked: Box<dyn Fn(io::Result<usize>)>,
}

define_class!(
    // SAFETY: NSObject has no rules for subclasses, and this doesn't implement Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "BlackmagicMenuTarget"]
    #[ivars = TargetState]
    struct Target;

    // SAFETY: NSObjectProtocol has no rules.
    unsafe impl NSObjectProtocol for Target {}

    impl Target {
        // SAFETY: AppKit calls it with the item that was clicked.
        /// Tells which line was clicked.
        #[unsafe(method(clicked:))]
        fn clicked(&self, item: &NSMenuItem) {
            let clicked = &self.ivars().clicked;
            let line = usize::try_from(item.tag()).map_err(io::Error::other);
            if let Err(error) = caught(|| clicked(line)) {
                // If telling is what crashes, nobody can hear it.
                let _ = caught(|| clicked(Err(error)));
            }
        }
    }
);

impl Target {
    /// A target that calls `clicked`.
    fn new(clicked: Box<dyn Fn(io::Result<usize>)>, main: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(main).set_ivars(TargetState { clicked });
        // SAFETY: It's the initializer of NSObject.
        unsafe { msg_send![super(this), init] }
    }
}

/// An icon that stays on the main thread.
pub struct Icon {
    item: Retained<NSStatusItem>,
    target: Retained<Target>,
    main: MainThreadMarker,
}

impl Icon {
    /// Adds an icon that calls `clicked` with the number of a line, or with what went wrong,
    /// failing outside of the main thread.
    pub fn new(clicked: impl Fn(io::Result<usize>) + 'static) -> io::Result<Self> {
        let main = MainThreadMarker::new()
            .ok_or_else(|| io::Error::other("only the main thread can have an icon"))?;
        let bar = NSStatusBar::systemStatusBar();
        Ok(Self {
            item: bar.statusItemWithLength(NSVariableStatusItemLength),
            target: Target::new(Box::new(clicked), main),
            main,
        })
    }

    /// The button that shows the picture.
    fn button(&self) -> io::Result<Retained<NSStatusBarButton>> {
        let button = self.item.button(self.main);
        button.ok_or_else(|| io::Error::other("the icon has no button"))
    }

    /// Whether macOS shows the icon, which the player can forbid in the system's settings.
    pub fn is_there(&self) -> bool {
        // Only icons that macOS really shows are listed here.
        let app = NSApplication::sharedApplication(self.main);
        app.accessibilityExtrasMenuBar().is_some()
    }

    /// Shows a PNG with its size in points, which macOS draws black or white and VoiceOver
    /// calls `name`.
    pub fn set_picture(&self, png: &[u8], size: (u32, u32), name: &str) -> io::Result<()> {
        let data = NSData::with_bytes(png);
        let picture = NSImage::initWithData(NSImage::alloc(), &data)
            .ok_or_else(|| io::Error::new(ErrorKind::InvalidData, "that isn't a picture"))?;
        picture.setSize(NSSize::new(size.0.into(), size.1.into()));
        picture.setTemplate(true);
        picture.setAccessibilityDescription(Some(&NSString::from_str(name)));
        self.button()?.setImage(Some(&picture));
        Ok(())
    }

    /// Shows a text instead of a picture.
    pub fn set_title(&self, title: &str) -> io::Result<()> {
        self.button()?.setTitle(&NSString::from_str(title));
        Ok(())
    }

    /// Changes what's in the menu.
    pub fn set_lines(&self, lines: &[Line]) {
        let menu = NSMenu::new(self.main);
        for (index, line) in lines.iter().enumerate() {
            let item = match line {
                Line::Separator => NSMenuItem::separatorItem(self.main),
                Line::Item(name) => {
                    let item = NSMenuItem::new(self.main);
                    item.setTitle(&NSString::from_str(name));
                    item.setTag(index as isize);
                    // SAFETY: The target has the method below, and the item forgets it once
                    // it's gone.
                    unsafe { item.setTarget(Some(&self.target)) };
                    // SAFETY: The method takes the item, as every action does.
                    unsafe { item.setAction(Some(sel!(clicked:))) };
                    item
                }
            };
            menu.addItem(&item);
        }
        self.item.setMenu(Some(&menu));
    }

    /// Takes the icon out of the menu bar.
    pub fn remove(self) {
        NSStatusBar::systemStatusBar().removeStatusItem(&self.item);
    }
}

#[cfg(test)]
mod test_menu_bar {
    use std::thread;

    use super::Icon;

    #[test]
    fn only_the_main_thread_has_icons() {
        let made = thread::spawn(|| Icon::new(|_| {}).is_ok());
        assert!(!made.join().unwrap());
    }
}
