//! Flower boxes, which are only a few rectangles.

use crate::{Flower, InstanceId, instance::seed};

const STEM: u32 = 0x3f7a45;
const LEAF: u32 = 0x5c9a54;
const GRASS: [u32; 3] = [0x4a8a4c, 0x5c9a54, 0x3f7a45];
const BOX: u32 = 0x8a4a2c;
const RIM: u32 = 0xa85c38;
const SPROUT: u32 = 0x6bb35c;
/// The middles of flowers, where yellow ones have a darker one.
const MIDDLES: [u32; 2] = [0xf2b632, 0xb8621f];
/// The petals along the progress of a task.
const MIXED_PETALS: [u32; 6] = [0xe9669b, 0xf6c445, 0x5b9fe0, 0x9a83e8, 0xf39ac0, 0xe8743b];
/// Puts any number of flowers next to each other without big gaps.
const GOLDEN: f32 = 0.618_034;

/// A rectangle of one colour, 0xRRGGBB, from the top left of its picture.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Block {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub color: u32,
}

fn block(x: f32, y: f32, width: f32, height: f32, color: u32) -> Block {
    Block {
        x: x.round(),
        y: y.round(),
        width,
        height,
        color,
    }
}

/// The box below a window, with a sprout for a `count` of 0 and only the wood for `None`,
/// where new flowers don't move the others.
pub fn flower_box(
    (width, height): (f32, f32),
    count: Option<usize>,
    flower: Flower,
    id: Option<&InstanceId>,
) -> Vec<Block> {
    let soil = height - 22.;
    let mut blocks = Vec::new();
    if let Some(count) = count {
        grow(&mut blocks, width, soil, count, flower, id.map_or(0, seed));
    }
    blocks.extend([
        block(4., soil, width - 8., 18., BOX),
        block(0., soil, width, 6., RIM),
        block(12., soil + 18., 10., 4., BOX),
        block(width - 22., soil + 18., 10., 4., BOX),
    ]);
    blocks
}

/// Adds grass and flowers, or a sprout.
fn grow(blocks: &mut Vec<Block>, width: f32, soil: f32, count: usize, flower: Flower, seed: u64) {
    /// How big a part of a flower is.
    const PART: f32 = 4.;
    let mut random = fastrand::Rng::with_seed(seed);
    let mut x = 10.;
    while x < width - 12. {
        let high = [4., 8., 8., 12.][random.usize(..4)];
        let high = if count == 0 { PART } else { high };
        let color = GRASS[random.usize(..3)];
        blocks.push(block(x, soil - high, PART * 2. + 1., high + 2., color));
        x += 9.;
    }
    let start = random.f32();
    for index in 0..count {
        let place = (start + index as f32 * GOLDEN).fract();
        let high = [20., 26., 32., 38.][random.usize(..4)];
        let petals = flower.petals()[usize::from(index % 3 == 2)];
        let at = (18. + (width - 40.) * place, soil - high);
        add_flower(blocks, at, soil, petals, PART);
    }
    if count == 0 {
        let middle = width / 2.;
        blocks.push(block(middle - 2., soil - 16., 4., 16., GRASS[0]));
        blocks.push(block(middle - 8., soil - 18., 6., 5., SPROUT));
        blocks.push(block(middle + 2., soil - 22., 6., 5., SPROUT));
    }
}

/// Only one flower, in a square whose sides are six `part`s long.
pub fn one_flower(flower: Flower, part: f32) -> Vec<Block> {
    let mut blocks = Vec::new();
    let at = (part * 2., part * 2.);
    add_flower(&mut blocks, at, part * 5., flower.petals()[0], part);
    blocks
}

/// What Forb is doing, with grass and flowers up to `done`, from 0 to 1.
pub fn progress_box((width, height): (f32, f32), done: f32) -> Vec<Block> {
    const PART: f32 = 3.;
    /// Always the same grass and flowers.
    const SEED: u64 = 4;
    let mut random = fastrand::Rng::with_seed(SEED);
    let soil = height - 12.;
    let end = (width * done).min(width - 6.);
    let mut blocks = Vec::new();
    let mut x = 6.;
    while x < width - 6. {
        let high = [3., 6., 6., 9.][random.usize(..4)];
        let color = GRASS[random.usize(..3)];
        if x < end {
            blocks.push(block(x, soil - high, 6., 9., color));
        }
        x += 6.;
    }
    let mut x = 16.;
    let mut index = 0;
    while x < end - 10. {
        let high = [14., 17., 20., 23.][random.usize(..4)];
        let petals = MIXED_PETALS[index % MIXED_PETALS.len()];
        add_flower(&mut blocks, (x, soil - high), soil, petals, PART);
        x += [21., 27., 33., 39.][random.usize(..4)];
        index += 1;
    }
    blocks.extend([
        block(2., soil + 3., width - 4., 9., BOX),
        block(0., soil, width, 4., RIM),
    ]);
    blocks
}

/// A plus of petals, a stem down to the soil and one leaf.
fn add_flower(blocks: &mut Vec<Block>, (x, y): (f32, f32), soil: f32, petals: u32, part: f32) {
    let (x, y) = (x.round(), y.round());
    let is_yellow = [0xf6c445, 0xffd36b].contains(&petals);
    blocks.extend([
        block(x, y + part, part, soil - y, STEM),
        block(x + part, y + part * 3., part, part, LEAF),
        block(x - part, y, part * 3., part, petals),
        block(x, y - part, part, part * 3., petals),
        block(x, y, part, part, MIDDLES[usize::from(is_yellow)]),
    ]);
}

#[cfg(test)]
mod test_flowers {
    use super::{flower_box, progress_box};
    use crate::{Flower, InstanceId};

    #[test]
    fn flowers_stay_where_they_are() {
        let id = InstanceId::random();
        let few = flower_box((212., 72.), Some(5), Flower::Pink, Some(&id));
        let more = flower_box((212., 72.), Some(6), Flower::Pink, Some(&id));
        assert_eq!(more.len(), few.len() + 5);
        assert!(few.iter().all(|it| more.contains(it)));
    }

    #[test]
    fn everything_is_inside() {
        for count in [None, Some(0), Some(1), Some(16)] {
            for it in flower_box(
                (212., 72.),
                count,
                Flower::Blue,
                Some(&InstanceId::random()),
            ) {
                assert!(it.x >= 0. && it.x + it.width <= 212., "{it:?}");
                assert!(it.y >= 0. && it.y + it.height <= 72., "{it:?}");
            }
        }
    }

    #[test]
    fn progress_only_grows() {
        let half = progress_box((700., 40.), 0.5);
        let more = progress_box((700., 40.), 0.6);
        assert!(half.len() < more.len());
        assert!(half.iter().all(|it| more.contains(it)));
        assert!(!progress_box((700., 40.), 0.).is_empty());
    }
}
