//! A picture behind the glass of a window: its panes are bent a little and shine, and have
//! drops, thick edges and bars between them.

use image::{RgbImage, Rgba, RgbaImage};

use super::{Daylight, SCALE, WindowShape, blur::blurred};

/// Red, green and blue, from 0 to 255.
type Color = [f32; 3];

const WHITE: Color = [255.; 3];
/// What glass does to every colour, and what it adds.
const TINT: (Color, Color) = ([0.9, 0.97, 0.97], [205., 224., 214.]);
/// How much of the added colour there is.
const TINT_SHARE: f32 = 0.07;
const SKY_GLOW: Color = [240., 250., 255.];
const MIST: Color = [242., 248., 246.];
const EDGE_GREEN: Color = [150., 206., 172.];
const FRAME_SHADOW: Color = [30., 52., 40.];
/// Where the streaks of light start and end, and how strong they are.
const STREAKS: [(f32, f32, f32); 4] = [
    (0.36, 0.6, 0.26),
    (0.645, 0.685, 0.22),
    (1.04, 1.22, 0.15),
    (1.25, 1.27, 0.12),
];
/// How far the picture moves behind a pane.
const SHIFT: f32 = 4.5;
/// How far away the frame's shadow reaches.
const SHADOW: f32 = 11.;
/// How out of focus the picture is behind mist, compared to its width.
const MIST_BLUR: f32 = 0.0115;
/// One drop for this many pixels of the window.
const DROPS: f32 = 900.;

/// Where the bars of a window are, and how its glass is cut.
struct Panes {
    width: f32,
    height: f32,
    /// The middles of the upright bars.
    columns: Vec<f32>,
    rows: Vec<f32>,
    bar: f32,
    /// How wide the bent edge of a pane is.
    edge: f32,
    /// Corners go in twice by this much.
    step: f32,
}

impl Panes {
    /// How wide a pane of the wide window should be.
    const WIDE: f32 = 204.;

    /// The bars of the window with this shape.
    fn of(shape: WindowShape) -> Self {
        let (width, height) = shape.size();
        let (width, height) = (width as f32, height as f32);
        let (columns, rows, bar, edge, step) = match shape {
            WindowShape::Card => (vec![104.], vec![72.], 5., 8., 8.),
            // Nobody draws glass on these.
            WindowShape::Tile => (Vec::new(), Vec::new(), 0., 1., 0.),
            WindowShape::Wide(_) => {
                let count = (width / Self::WIDE).round().max(1.);
                let columns = (1..count as usize).map(|it| it as f32 * width / count);
                (columns.collect(), vec![120.], 8., 12., 12.)
            }
            WindowShape::Player => (vec![158.], vec![150., 295.], 7., 11., 10.),
            WindowShape::New => (vec![157., 315.], vec![135.], 7., 11., 10.),
        };
        Self {
            width,
            height,
            columns,
            rows,
            bar,
            edge,
            step,
        }
    }

    /// The pane at `x`, `y`, counted from the top left.
    fn index(&self, x: f32, y: f32) -> usize {
        let column = self.columns.iter().filter(|it| **it < x).count();
        let row = self.rows.iter().filter(|it| **it < y).count();
        row * (self.columns.len() + 1) + column
    }

    /// How many panes there are.
    fn count(&self) -> usize {
        (self.columns.len() + 1) * (self.rows.len() + 1)
    }

    /// How far a point is from the edge of its pane, at most 0 on a bar and outside.
    fn depth(&self, x: f32, y: f32) -> f32 {
        let along = |at: f32, end: f32, bars: &[f32]| {
            let bars = bars.iter().map(|it| (at - it).abs() - self.bar / 2.);
            bars.fold(at.min(end - at), f32::min)
        };
        let depth = along(x, self.width, &self.columns).min(along(y, self.height, &self.rows));
        depth.min(self.corner_depth(x, y))
    }

    /// How far a point is from the nearest corner that's cut out.
    fn corner_depth(&self, x: f32, y: f32) -> f32 {
        let (x, y) = (x.min(self.width - x), y.min(self.height - y));
        let from = |width: f32, height: f32| (x - width).max(0.).hypot((y - height).max(0.));
        from(2. * self.step, self.step).min(from(self.step, 2. * self.step))
    }

    /// Where the middle of the pane is from a point near its edge, one long.
    fn inwards(&self, x: f32, y: f32) -> (f32, f32) {
        const NEAR: f32 = 1.;
        let across = self.depth(x + NEAR, y) - self.depth(x - NEAR, y);
        let down = self.depth(x, y + NEAR) - self.depth(x, y - NEAR);
        let length = across.hypot(down).max(1e-3);
        (across / length, down / length)
    }
}

/// Mixes a `share` of `other` into `color`.
fn mix(color: &mut Color, other: Color, share: f32) {
    for (part, other) in color.iter_mut().zip(other) {
        *part += (other - *part) * share;
    }
}

/// The colour of `picture` between its pixels at `x` and `y` from 0 to 1, mirrored outside.
fn sample(picture: &RgbImage, x: f32, y: f32) -> Color {
    let place = |at: f32, end: u32| {
        let last = (end - 1) as f32;
        let at = (at.abs() * end as f32 - 0.5).max(0.);
        let at = if at > last {
            (2. * last - at).max(0.)
        } else {
            at
        };
        let low = at as u32;
        (low, (low + 1).min(end - 1), at.fract())
    };
    let (left, right, x) = place(x, picture.width());
    let (top, bottom, y) = place(y, picture.height());
    let at = |x, y| picture.get_pixel(x, y).0.map(f32::from);
    let mut above = at(left, top);
    mix(&mut above, at(right, top), x);
    let mut below = at(left, bottom);
    mix(&mut below, at(right, bottom), x);
    mix(&mut above, below, y);
    above
}

/// Soft noise from 0 to 1, in patches.
struct Noise {
    values: Vec<f32>,
    columns: usize,
}

impl Noise {
    /// How big a patch is.
    const PATCH: f32 = 26.;

    /// Random values for the whole window.
    fn new(panes: &Panes, random: &mut fastrand::Rng) -> Self {
        let columns = (panes.width / Self::PATCH) as usize + 2;
        let rows = (panes.height / Self::PATCH) as usize + 2;
        let values = (0..columns * rows).map(|_| random.f32()).collect();
        Self { values, columns }
    }

    /// The noise at one place, soft between the values around it.
    fn at(&self, x: f32, y: f32) -> f32 {
        let (x, y) = (x / Self::PATCH, y / Self::PATCH);
        let (column, row) = (x as usize, y as usize);
        let soft = |it: f32| it * it * (3. - 2. * it);
        let (x, y) = (soft(x.fract()), soft(y.fract()));
        let line = |row: usize| {
            let start = row * self.columns + column;
            self.values[start] * (1. - x) + self.values[start + 1] * x
        };
        line(row) * (1. - y) + line(row + 1) * y
    }
}

/// How the light falls on the glass.
struct Shine {
    reflections: f32,
    mist: f32,
    bars: Color,
}

impl Shine {
    /// The shine at this time of the day.
    fn at(light: Daylight) -> Self {
        if light.is_night() {
            Self {
                reflections: 0.62,
                mist: 0.35,
                bars: [51., 71., 76.],
            }
        } else {
            Self {
                reflections: 1.,
                mist: 0.8,
                bars: [253., 251., 241.],
            }
        }
    }
}

/// Draws `source` behind a window, always the same for one `seed`.
pub(super) fn glass(
    source: &RgbImage,
    shape: WindowShape,
    light: Daylight,
    seed: u64,
) -> RgbaImage {
    let panes = Panes::of(shape);
    let shine = Shine::at(light);
    let mut random = fastrand::Rng::with_seed(seed);
    let shifts: Vec<[f32; 3]> = (0..panes.count())
        .map(|_| [0; 3].map(|_| random.f32() * 2. - 1.))
        .collect();
    let noise = Noise::new(&panes, &mut random);
    let misty = blurred(source, MIST_BLUR);
    // The source covers the window, with its middle in the middle.
    let ratio = source.width() as f32 / source.height() as f32;
    let shown = panes.width / panes.height;
    let (share_x, share_y) = if ratio > shown {
        (shown / ratio, 1.)
    } else {
        (1., ratio / shown)
    };
    let wave = (seed % 100) as f32;

    let mut picture = RgbaImage::from_fn(
        panes.width as u32 * SCALE,
        panes.height as u32 * SCALE,
        |pixel_x, pixel_y| {
            let x = (pixel_x as f32 + 0.5) / SCALE as f32;
            let y = (pixel_y as f32 + 0.5) / SCALE as f32;
            if panes.corner_depth(x, y) <= 0. {
                return Rgba([0; 4]);
            }
            let depth = panes.depth(x, y);
            if depth <= 0. {
                return solid(bar_color(&panes, &shine, x, y));
            }

            let shift = shifts[panes.index(x, y)];
            let is_edge = depth < SHADOW.max(panes.edge);
            let (across, down) = if is_edge {
                panes.inwards(x, y)
            } else {
                (0., 0.)
            };
            let bend = (1. - depth / panes.edge).max(0.).powf(1.6) * panes.edge * 1.5;
            let bent_x = x + across * bend + (y / 23. + wave).sin() * 1.1 + shift[0] * SHIFT;
            let bent_y = y + down * bend + (x / 31. + wave * 2.).sin() * 0.8 + shift[1] * SHIFT;
            let from_x = 0.5 + (bent_x / panes.width - 0.5) * share_x;
            let from_y = 0.5 + (bent_y / panes.height - 0.5) * share_y;
            let mut color = sample(source, from_x, from_y);

            let from_middle = (x / panes.width - 0.5).abs() * 2.;
            let mist = (y / panes.height - 0.66) * 1.9
                + (from_middle - 0.62) * 0.9
                + (noise.at(x, y) - 0.5) * 0.55;
            let mist = mist.clamp(0., 0.6) * shine.mist;
            if mist > 0. {
                mix(&mut color, sample(&misty, from_x, from_y), mist);
            }
            for (part, share) in color.iter_mut().zip(TINT.0) {
                *part *= share;
            }
            mix(&mut color, TINT.1, TINT_SHARE);
            reflect(&mut color, &panes, &shine, x, y, shift[2] * 0.045);
            mix(&mut color, MIST, mist * 0.45);
            if is_edge {
                cut(&mut color, depth, panes.edge, across * 0.6 + down * 0.8);
            }
            solid(color)
        },
    );
    add_drops(&mut picture, &panes, shine.mist, &mut random);
    picture
}

/// A colour without transparency, for a picture.
fn solid(color: Color) -> Rgba<u8> {
    let [red, green, blue] = color.map(|it| it.clamp(0., 255.) as u8);
    Rgba([red, green, blue, 255])
}

/// The bar at a point, with a darker line on the side that's away from the light.
fn bar_color(panes: &Panes, shine: &Shine, x: f32, y: f32) -> Color {
    let is_shaded = |at: f32, bars: &[f32]| {
        let mut from = bars.iter().map(|it| at - it);
        from.any(|it| it.abs() <= panes.bar / 2. && it > panes.bar * 0.22)
    };
    let mut color = shine.bars;
    let on_column = panes
        .columns
        .iter()
        .any(|it| (x - it).abs() <= panes.bar / 2.);
    let on_row = panes.rows.iter().any(|it| (y - it).abs() <= panes.bar / 2.);
    let shaded_x = is_shaded(x, &panes.columns) && !on_row;
    let shaded_y = is_shaded(y, &panes.rows) && !on_column;
    if shaded_x || shaded_y {
        color = [190., 208., 196.];
    }
    color
}

/// Adds the sky's glow from the top left, and slanted streaks that every pane moves a little.
fn reflect(color: &mut Color, panes: &Panes, shine: &Shine, x: f32, y: f32, moved: f32) {
    const SOFT: f32 = 0.006;
    let along = (x + y * 0.62) / panes.width.min(panes.height * 1.6) + moved;
    let glow = (0.62 - along).clamp(0., 1.) * 0.42;
    mix(color, SKY_GLOW, glow * shine.reflections);
    let fading = 1. - ((y / panes.height - 0.25) / 0.95).clamp(0., 1.) * 0.65;
    // A wide window gets them again and again.
    let along = along % 1.75;
    for (from, to, strength) in STREAKS {
        let soft = |it: f32| (it / SOFT).clamp(0., 1.);
        let share = soft(along - from) * soft(to - along) * strength;
        mix(color, WHITE, share * fading * shine.reflections);
    }
}

/// Makes the edge of a pane look thick, with `lit` above 0 where the frame's shadow falls.
fn cut(color: &mut Color, depth: f32, edge: f32, lit: f32) {
    let near = |reach: f32| (1. - depth / reach).max(0.);
    let (shadow, light) = (lit.clamp(0., 1.), (-lit).clamp(0., 1.));
    mix(color, EDGE_GREEN, near(edge * 0.75).powf(1.4) * 0.42);
    mix(color, FRAME_SHADOW, near(SHADOW).powi(2) * shadow * 0.42);
    let line = (depth - edge * 0.62) / 0.85;
    let line = (-line * line).exp();
    mix(color, WHITE, line * (0.28 + 0.52 * light + 0.25 * shadow));
}

/// Adds drops of water, most of them in the lower corners.
fn add_drops(picture: &mut RgbaImage, panes: &Panes, mist: f32, random: &mut fastrand::Rng) {
    let count = (panes.width * panes.height / DROPS * mist) as usize;
    for _ in 0..count {
        let x = random.f32() * panes.width;
        // Two of them make high places rarer.
        let height = random.f32() * random.f32() * 0.5;
        let y = (1. - height) * panes.height;
        let radius = 0.7 + random.f32() * 1.3;
        let is_middle = (x / panes.width - 0.5).abs() * 2. < 0.35;
        if is_middle && random.f32() < 0.6 || panes.depth(x, y) < radius + 1. {
            continue;
        }
        let circles = [
            (0., 0., 1., [140., 165., 150.]),
            (0.2, 0.3, 0.65, [232., 242., 236.]),
            (-0.35, -0.4, 0.25, WHITE),
        ];
        for (across, down, size, color) in circles {
            let middle = (x + across * radius, y + down * radius);
            add_circle(picture, middle, (size * radius).max(0.5), color);
        }
    }
}

/// Adds light in a circle with a soft edge.
fn add_circle(picture: &mut RgbaImage, (x, y): (f32, f32), radius: f32, color: Color) {
    const SOLID: f32 = 0.65;
    let scale = SCALE as f32;
    let (x, y, radius) = (x * scale, y * scale, radius * scale);
    let range = |at: f32, end: u32| {
        let from = (at - radius - 1.).max(0.) as u32;
        from..((at + radius + 2.) as u32).min(end)
    };
    let (width, height) = picture.dimensions();
    for row in range(y, height) {
        for column in range(x, width) {
            let from = (column as f32 + 0.5 - x).hypot(row as f32 + 0.5 - y);
            let share = (radius - from + 0.5).clamp(0., 1.) * SOLID;
            let pixel = picture.get_pixel_mut(column, row);
            let [red, green, blue, _] = pixel.0.map(f32::from);
            let mut mixed = [red, green, blue];
            mix(&mut mixed, color, share);
            if share > 0. {
                *pixel = solid(mixed);
            }
        }
    }
}
