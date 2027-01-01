//! Text that shows all of itself when the pointer is on it, if it was cut off.

use gpui_kit::{component::tooltip::Tooltip, *};

/// How wide a tooltip can be before its text goes on in the next line.
pub(crate) const WIDEST: Pixels = px(420.);

/// How many letters a tooltip can have, as nobody wants a whole window of them.
const LONGEST: usize = 1000;

/// `text`, with a tooltip if there isn't enough space for all of it.
pub(crate) fn full_text(text: impl Into<SharedString>) -> FullText {
    let text = text.into();
    shortened(text.clone(), text)
}

/// Like `full_text`, for a text that's already a shorter form of `all`.
pub(crate) fn shortened(text: impl Into<SharedString>, all: impl Into<SharedString>) -> FullText {
    let (text, all) = (text.into(), all.into());
    let styled = StyledText::new(text.clone());
    let layout = styled.layout().clone();
    let id = ElementId::Name(format!("full-{all}").into());
    FullText {
        inside: div().id(id).child(styled),
        layout,
        text,
        all,
    }
}

/// Text on one line that knows whether it was cut off.
pub(crate) struct FullText {
    inside: Stateful<Div>,
    layout: TextLayout,
    text: SharedString,
    all: SharedString,
}

impl Element for FullText {
    type RequestLayoutState = <Stateful<Div> as Element>::RequestLayoutState;
    type PrepaintState = <Stateful<Div> as Element>::PrepaintState;

    /// The ID of the text itself.
    fn id(&self) -> Option<ElementId> {
        Element::id(&self.inside)
    }

    /// Nowhere, which only matters for debugging.
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    /// Lays out the text itself.
    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        self.inside.request_layout(id, inspector, window, cx)
    }

    /// Adds the tooltip if the text doesn't fit.
    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        // Only now it's known how much fits, and a tooltip that's always there would hide the
        // one of something around the text.
        let shown = window.content_mask().bounds;
        let is_cut =
            bounds.right() > shown.right() + px(1.) || bounds.left() < shown.left() - px(1.);
        if is_cut || self.text != self.all || self.layout.text() != self.text.as_ref() {
            let all = match self.all.char_indices().nth(LONGEST) {
                Some((end, _)) => format!("{}…", &self.all[..end]).into(),
                None => self.all.clone(),
            };
            self.inside.interactivity().tooltip(move |window, cx| {
                Tooltip::new(all.clone()).max_w(WIDEST).build(window, cx)
            });
        }
        self.inside
            .prepaint(id, inspector, bounds, layout, window, cx)
    }

    /// Paints the text itself.
    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.inside
            .paint(id, inspector, bounds, layout, prepaint, window, cx);
    }
}
