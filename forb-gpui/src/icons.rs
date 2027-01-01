//! Every icon that Forb uses, where one that's missing here stays invisible.

use std::borrow::Cow;

use gpui_kit::{
    AssetSource, Result, SharedString,
    assets::{Assets, icon_assets},
    component::Icon,
};

icon_assets!(
    MoreIcons,
    [
        Activity,
        ArrowLeft,
        ArrowLeftRight,
        ArrowRight,
        ArrowUp,
        ArrowUpDown,
        Camera,
        Clock,
        CopyPlus,
        Cpu,
        Download,
        GripVertical,
        FileArchive,
        FileUp,
        Gamepad2,
        HardDrive,
        House,
        Image,
        ImageOff,
        Import,
        LayoutGrid,
        Leaf,
        List,
        ListChecks,
        Lock,
        Maximize2,
        MemoryStick,
        Newspaper,
        Package,
        Palette,
        Puzzle,
        Rotate3d,
        RotateCw,
        ScrollText,
        Server,
        Shirt,
        SlidersHorizontal,
        Sprout,
        Trash,
        Undo2,
        UserSearch,
        ZoomIn,
    ]
);

/// Icons that Forb drew itself, by path.
const OWN: [(&str, &[u8]); 2] = [
    (PLAY, include_bytes!("../assets/icons/play-filled.svg")),
    (STOP, include_bytes!("../assets/icons/stop-filled.svg")),
];
const PLAY: &str = "icons/play-filled.svg";
const STOP: &str = "icons/stop-filled.svg";

/// The icon of Play.
pub(crate) fn play() -> Icon {
    Icon::empty().path(PLAY)
}

/// The icon of Stop.
pub(crate) fn stop() -> Icon {
    Icon::empty().path(STOP)
}

/// The icons of the components, and a few more.
pub(crate) struct Icons;

impl AssetSource for Icons {
    /// The file of an icon, from Forb or the window library.
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if let Some((_, own)) = OWN.iter().find(|(it, _)| *it == path) {
            return Ok(Some(Cow::Borrowed(own)));
        }
        match MoreIcons.load(path)? {
            Some(icon) => Ok(Some(icon)),
            None => Assets.load(path),
        }
    }

    /// The paths of the icons below `path`.
    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut paths = Assets.list(path)?;
        paths.extend(MoreIcons.list(path)?);
        let own = OWN.iter().filter(|(it, _)| it.starts_with(path));
        paths.extend(own.map(|(it, _)| SharedString::from(*it)));
        Ok(paths)
    }
}
