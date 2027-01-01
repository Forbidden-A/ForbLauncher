//! The pixelated boxes, messages and light that everything is drawn on.

use forb_core::Block;
use gpui_kit::{base::LogicalStyledExt, *};

use crate::theme::look;

/// How far each of the two steps in a card's corner goes in.
pub(crate) const STEP: Pixels = px(8.);

/// The same for messages, which are smaller than cards.
pub(crate) const NOTICE_STEP: Pixels = px(3.);

/// A box whose corners go in like stairs, in two steps.
pub(crate) fn stepped(color: Hsla, step: Pixels) -> Div {
    let steps = canvas(
        |_, _, _| {},
        move |bounds, (), window, _| paint_steps(bounds, step, color, window),
    );
    div()
        .relative()
        .child(steps.absolute().inset_0().size_full())
}

/// Paints a stepped box in rows that don't overlap, for colours that shine through.
fn paint_steps(bounds: Bounds<Pixels>, step: Pixels, color: Hsla, window: &mut Window) {
    let Bounds { origin, size } = bounds;
    let mut row = |inset: Pixels, from: Pixels, to: Pixels| {
        let from = origin + point(inset, from);
        let to = origin + point(size.width - inset, to);
        window.paint_quad(fill(Bounds::from_corners(from, to), color));
    };
    let bottom = size.height;
    row(step * 2., px(0.), step);
    row(step, step, step * 2.);
    row(px(0.), step * 2., bottom - step * 2.);
    row(step, bottom - step * 2., bottom - step);
    row(step * 2., bottom - step, bottom);
}

/// The shape of `stepped` as shadows without blur, for components that only let their shadow
/// be changed, where `color` has to be opaque, as they overlap.
pub(crate) fn stepped_shadows(color: Hsla, step: Pixels) -> Vec<BoxShadow> {
    let part = |x: f32, y: f32, inset: f32| {
        BoxShadow::new(step * x, step * y, color).spread_radius(-step * inset)
    };
    // Two that are moved apart are as wide or as high as the whole.
    vec![
        part(-2., 0., 2.),
        part(2., 0., 2.),
        part(0., -2., 2.),
        part(0., 2., 2.),
        part(0., 0., 1.),
    ]
}

/// The card that most things are on.
pub(crate) fn card(cx: &App) -> Div {
    stepped(look(cx).panel, STEP)
}

/// Draws rectangles from the top left of their space.
pub(crate) fn blocks(blocks: Vec<Block>) -> Canvas<()> {
    canvas(
        |_, _, _| {},
        move |bounds, (), window, _| {
            for it in &blocks {
                let at = bounds.origin + point(px(it.x), px(it.y));
                let bounds = Bounds::new(at, size(px(it.width), px(it.height)));
                window.paint_quad(fill(bounds, rgb(it.color)));
            }
        },
    )
}

/// The box around a message on a page.
pub(crate) fn notice(color: Hsla) -> Div {
    stepped(color, NOTICE_STEP)
        .flex_none()
        .flex()
        .gap(px(10.))
        .px(px(14.))
        .py(px(10.))
}

/// A dot that shows how an instance is doing.
pub(crate) fn dot(color: Hsla) -> Div {
    div().size(px(7.)).flex_none().rounded_full().bg(color)
}

/// The light around a running instance, behind its card, where `blur` is how soft it is.
pub(crate) fn glow(blur: Pixels, cx: &App) -> Div {
    let strength = if look(cx).dark { 0.6 } else { 0.45 };
    let glow_color = look(cx).running_frame.unwrap_or(rgb(0xffa046).into());
    let shadow = BoxShadow {
        color: glow_color.opacity(strength),
        offset: point(px(0.), px(0.)),
        // The light reaches farther than this, and pages cut off what they have no space for.
        blur_radius: blur,
        spread_radius: px(5.),
        inset: false,
    };
    div()
        .absolute()
        .inset(STEP)
        .rounded(px(16.))
        .shadow(vec![shadow])
}

/// A message across the page.
pub(crate) fn strip(color: Hsla, cx: &App) -> Div {
    stepped(color, NOTICE_STEP)
        .flex()
        .flex_row_dir(cx)
        .items_center()
        .flex_none()
        .gap(px(10.))
        .px(px(16.))
        .py(px(10.))
}

#[cfg(test)]
mod test_steps {
    use gpui_kit::{Bounds, black, point, px, size};

    use super::stepped_shadows;

    #[test]
    fn shadows_have_the_shape_of_a_card() {
        let (width, height) = (100, 60);
        let bounds = Bounds::new(point(px(0.), px(0.)), size(px(100.), px(60.)));
        let shadows = stepped_shadows(black(), px(8.));
        let parts = shadows.iter();
        let parts: Vec<_> = parts
            .map(|it| (bounds + it.offset).dilate(it.spread_radius))
            .collect();
        for x in -5..width + 5 {
            for y in -5..height + 5 {
                // How far it is from the closest edges.
                let (from_side, from_end) = (x.min(width - 1 - x), y.min(height - 1 - y));
                let is_inside = match from_end {
                    ..0 => false,
                    0..8 => from_side >= 16,
                    8..16 => from_side >= 8,
                    _ => from_side >= 0,
                };
                let at = point(px(x as f32 + 0.5), px(y as f32 + 0.5));
                let is_covered = parts.iter().any(|it| it.contains(&at));
                assert_eq!(is_covered, is_inside, "{x}, {y}");
            }
        }
    }
}
