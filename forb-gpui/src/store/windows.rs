//! The drawn windows that stand for instances, and the picture behind the whole page.

use std::{collections::HashMap, path::PathBuf, sync::Arc, time::Duration};

use forb_core::{
    Daylight, Frame, Instance, InstanceId, PlayState, Scenery, WindowPicture, WindowShape,
};
use gpui_kit::*;
use tracing::warn;

use super::Store;
use crate::{pictures, theme::look};

/// How long the player has to stop resizing until the wide window is drawn again.
const RESIZE_DELAY: Duration = Duration::from_millis(250);

/// Where a picture of an instance is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Place {
    /// In a list or tab.
    Tile,
    Card,
    Wide,
}

impl From<WindowShape> for Place {
    /// The place that a shape is drawn for.
    fn from(shape: WindowShape) -> Self {
        match shape {
            WindowShape::Tile => Self::Tile,
            WindowShape::Wide(_) => Self::Wide,
            WindowShape::Card | WindowShape::Player | WindowShape::New => Self::Card,
        }
    }
}

/// A picture on the screen, with the key that says what it was drawn from.
struct Shown {
    key: String,
    picture: Arc<RenderImage>,
}

/// What an instance's pictures depend on.
#[derive(Clone, PartialEq)]
struct Drawn {
    id: InstanceId,
    frame: Frame,
    icon: Option<PathBuf>,
    scenery: Scenery,
    light: Daylight,
}

/// Every picture that's shown right now.
pub(crate) struct Windows {
    background: Option<Shown>,
    pictures: HashMap<(InstanceId, Place), Shown>,
    /// The instances as they were drawn last.
    drawn: Vec<Drawn>,
    drawing: Task<()>,
    /// The width of each wide window that a page shows.
    widths: HashMap<InstanceId, u32>,
    drawing_wide: Task<()>,
}

impl Default for Windows {
    /// No pictures, with nothing being drawn.
    fn default() -> Self {
        Self {
            background: None,
            pictures: HashMap::new(),
            drawn: Vec::new(),
            drawing: Task::ready(()),
            widths: HashMap::new(),
            drawing_wide: Task::ready(()),
        }
    }
}

impl Store {
    /// The colours behind everything, once they're there.
    pub(crate) fn background(&self) -> Option<Arc<RenderImage>> {
        Some(self.windows.background.as_ref()?.picture.clone())
    }

    /// A picture of an instance, once it's there.
    pub(crate) fn window(&self, id: &InstanceId, place: Place) -> Option<Arc<RenderImage>> {
        let shown = self.windows.pictures.get(&(id.clone(), place))?;
        Some(shown.picture.clone())
    }

    /// The light in an instance's window, which is on while it runs.
    fn light(&self, instance: &Instance, cx: &App) -> Daylight {
        let is_running = matches!(
            self.play_state(&instance.id),
            PlayState::Running | PlayState::Quitting
        );
        match (look(cx).dark, is_running) {
            (false, _) => Daylight::Day,
            (true, false) => Daylight::Night,
            (true, true) => Daylight::Lit,
        }
    }

    /// Draws every window again if something about the instances changed.
    pub(super) fn draw_changed_windows(&mut self, cx: &mut Context<Self>) {
        let drawn = self.to_draw(cx);
        if drawn != self.windows.drawn {
            self.draw_windows(cx);
        }
    }

    /// What the pictures of all instances depend on right now.
    fn to_draw(&self, cx: &App) -> Vec<Drawn> {
        let instances = self.instances.instances.iter();
        let drawn = instances.map(|it| Drawn {
            id: it.id.clone(),
            frame: it.frame,
            icon: it.icon.clone(),
            scenery: it.scenery.clone(),
            light: self.light(it, cx),
        });
        drawn.collect()
    }

    /// Looks whether any picture should be another one now, e.g., for a new screenshot.
    pub(super) fn draw_windows(&mut self, cx: &mut Context<Self>) {
        self.windows.drawn = self.to_draw(cx);
        let drawn = self.windows.drawn.clone();
        let is_there = |id: &InstanceId| drawn.iter().any(|it| it.id == *id);
        self.windows.widths.retain(|id, _| is_there(id));
        let picture_keys: Vec<_> = self.windows.pictures.keys().cloned().collect();
        for key in picture_keys.into_iter().filter(|(id, _)| !is_there(id)) {
            if let Some(old) = self.windows.pictures.remove(&key) {
                cx.drop_image(old.picture, None);
            }
        }

        let forb = self.forb.clone();
        self.windows.drawing = cx.spawn(async move |this, cx| {
            let known_key = this.read_with(cx, |this, _| {
                let background = this.windows.background.as_ref();
                background.map(|it| it.key.clone())
            });
            let known_key = known_key.ok().flatten();
            match forb.background(known_key.as_deref()).await {
                Ok(new) => {
                    let _ = this.update(cx, |this, cx| this.show_background(new, cx));
                }
                Err(error) => warn!("can't draw the background: {error}"),
            }
            // Cards first, which Home shows.
            for shape in [WindowShape::Card, WindowShape::Tile] {
                for it in &drawn {
                    let light = if shape == WindowShape::Tile {
                        Daylight::Day
                    } else {
                        it.light
                    };
                    Self::draw(&this, &it.id, shape, light, cx).await;
                }
            }
        });
        self.draw_wide_windows(Duration::ZERO, cx);
    }

    /// Draws one picture, unless it's already there.
    async fn draw(
        this: &WeakEntity<Self>,
        id: &InstanceId,
        shape: WindowShape,
        light: Daylight,
        cx: &mut AsyncApp,
    ) {
        let key = (id.clone(), Place::from(shape));
        let known = this.read_with(cx, |this, _| {
            let known = this.windows.pictures.get(&key);
            (this.forb.clone(), known.map(|it| it.key.clone()))
        });
        let Ok((forb, known)) = known else {
            return;
        };
        match forb.window(id, shape, light, known.as_deref()).await {
            Ok(None) => {}
            Ok(Some(new)) => {
                let _ = this.update(cx, |this, cx| {
                    let Some(new) = shown(new) else {
                        return;
                    };
                    if let Some(old) = this.windows.pictures.insert(key, new) {
                        cx.drop_image(old.picture, None);
                    }
                    cx.notify();
                });
            }
            Err(error) => warn!("can't draw the window of {id}: {error}"),
        }
    }

    /// Replaces the picture behind everything, freeing the old one, or keeps it if there's no new
    /// one.
    fn show_background(&mut self, new_picture: Option<WindowPicture>, cx: &mut Context<Self>) {
        let Some(new_picture) = new_picture.and_then(shown) else {
            return;
        };
        if let Some(old) = self.windows.background.replace(new_picture) {
            cx.drop_image(old.picture, None);
        }
        cx.notify();
    }

    /// Makes the instance's wide window as wide as its page needs it.
    pub(crate) fn want_wide_window(&mut self, id: &InstanceId, width: u32, cx: &mut Context<Self>) {
        let before = self.windows.widths.insert(id.clone(), width);
        if before != Some(width) {
            let delay = before.map_or(Duration::ZERO, |_| RESIZE_DELAY);
            self.draw_wide_windows(delay, cx);
        }
    }

    /// Draws the wide windows that pages show after `delay`, where a newer call replaces this one.
    fn draw_wide_windows(&mut self, delay: Duration, cx: &mut Context<Self>) {
        let wide = self.windows.widths.iter().filter_map(|(id, width)| {
            let light = self.light(self.instances.get(id)?, cx);
            Some((id.clone(), *width, light))
        });
        let wide: Vec<_> = wide.collect();
        self.windows.drawing_wide = cx.spawn(async move |this, cx| {
            if !delay.is_zero() {
                cx.background_executor().timer(delay).await;
            }
            for (id, width, light) in wide {
                Self::draw(&this, &id, WindowShape::Wide(width), light, cx).await;
            }
        });
    }
}

/// Prepares a picture from core for GPUI, or `None` if that fails.
fn shown(new: WindowPicture) -> Option<Shown> {
    let picture = pictures::drawn(new.drawing)?;
    Some(Shown {
        key: new.key,
        picture,
    })
}
