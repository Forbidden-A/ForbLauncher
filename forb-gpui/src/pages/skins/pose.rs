//! From where the figure is seen, and how that changes.

use std::f32::consts::{PI, TAU};

use forb_core::Camera;

use super::FIGURE;

/// How many pixels a picture has for each of the window's, for Retina displays.
pub(super) const SHARPNESS: f32 = 2.;
/// How big a pixel of the figure's skin is.
const UNIT: f32 = 10.75;
/// How far the figure is turned at first, which shows a bit of its side too.
pub(super) const YAW: f32 = 0.5;
/// How far the figure is seen from above, which shows a bit of the top of its head.
pub(super) const PITCH: f32 = 0.22;
/// How much bigger the figure can get.
pub(super) const MOST_ZOOM: f32 = 4.;

/// From where the figure is seen.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Pose {
    pub(super) yaw: f32,
    pub(super) pitch: f32,
    pub(super) zoom: f32,
    /// How far the figure is from the middle of its picture, to the right and down.
    pub(super) shift: (f32, f32),
}

impl Pose {
    /// How the figure is seen at first.
    pub(super) const START: Self = Self {
        yaw: YAW,
        pitch: PITCH,
        zoom: 1.,
        shift: (0., 0.),
    };

    /// Turns the figure after the pointer.
    pub(super) fn turn(&mut self, (right, down): (f32, f32)) {
        /// How far the pointer moves for one radian.
        const WAY: f32 = 80.;

        self.yaw = (self.yaw + right / WAY) % TAU;
        self.pitch = (self.pitch + down / WAY).clamp(-PI / 2., PI / 2.);
    }

    /// Makes the figure `times` as big, where what's at `place` from the middle stays there.
    pub(super) fn zoom(&mut self, times: f32, place: (f32, f32)) {
        let zoom = (self.zoom * times).clamp(1., MOST_ZOOM);
        let times = zoom / self.zoom;
        let shift = |shift: f32, place: f32, side: f32| {
            let most = side / 2. * (zoom - 1.);
            (place - (place - shift) * times).clamp(-most, most)
        };
        self.shift = (
            shift(self.shift.0, place.0, FIGURE.0),
            shift(self.shift.1, place.1, FIGURE.1),
        );
        self.zoom = zoom;
    }

    /// The camera for the big picture.
    pub(super) fn camera(&self) -> Camera {
        Camera {
            yaw: self.yaw,
            pitch: self.pitch,
            unit: UNIT * SHARPNESS * self.zoom,
            shift: (self.shift.0 * SHARPNESS, self.shift.1 * SHARPNESS),
            size: sharp(FIGURE),
        }
    }
}

/// How many pixels a picture with this size in the window has.
pub(super) fn sharp((width, height): (f32, f32)) -> (u32, u32) {
    ((width * SHARPNESS) as u32, (height * SHARPNESS) as u32)
}
