//! What's in the menu of an icon in the menu bar or taskbar.

/// A line of the menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Line {
    Separator,
    Item(String),
}
