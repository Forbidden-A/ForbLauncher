//! Links to the sections of a page that scrolls.

use std::{cell::RefCell, mem, rc::Rc};

use gpui_kit::{base::LogicalStyledExt, prelude::FluentBuilder, *};

use crate::{
    full_text::full_text,
    theme::look,
    widgets::{self, subtitle},
};

/// The space above the first section.
const PADDING: Pixels = px(14.);
/// How much of a section can be hidden while its link is the current one.
const HIDDEN: Pixels = px(20.);

/// Where the linked sections of a page are.
#[derive(Default)]
struct Places {
    /// How far each linked section is from the top.
    tops: Vec<(SharedString, Pixels)>,
    /// The one that its link points to.
    current: usize,
}

/// Where the sections of a page are, shared by everything that draws a part of it.
#[derive(Clone, Default)]
pub(crate) struct Sections {
    scroll: ScrollHandle,
    places: Rc<RefCell<Places>>,
}

impl Sections {
    /// Scrolls to the first section.
    pub(crate) fn go_to_top(&self) {
        self.scroll.set_offset(Point::default());
        self.places.borrow_mut().current = 0;
    }

    /// The page with the sections, whose links follow the player through it.
    pub(crate) fn page(&self, id: &'static str) -> Stateful<Div> {
        let sections = self.clone();
        div()
            .id(id)
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .on_scroll(move |_, window, cx| {
                let sections = sections.clone();
                // The page moves right after this.
                window.defer(cx, move |window, _| {
                    sections.follow();
                    window.refresh();
                });
            })
            .pt(PADDING)
            .pb(px(24.))
    }

    /// Marks the link of the section that's visible now.
    fn follow(&self) {
        let top = -self.scroll.offset().y - HIDDEN;
        let mut places = self.places.borrow_mut();
        let bottom = top + self.scroll.bounds().size.height;
        let tops = places.tops.iter().map(|it| it.1).enumerate();
        let shown = tops.clone().filter(|(_, it)| (top..bottom).contains(it));
        let first = shown.min_by(|(_, one), (_, other)| one.cmp(other));
        // A long section can fill the page without its title.
        let above = tops.filter(|(_, it)| *it < top);
        let above = above.max_by(|(_, one), (_, other)| one.cmp(other));
        if let Some((index, _)) = first.or(above) {
            places.current = index;
        }
        // The last sections can't get to the top.
        let offset = self.scroll.offset().y;
        if offset < px(0.) && -offset >= self.scroll.max_offset().y - px(1.) {
            places.current = places.tops.len().saturating_sub(1);
        }
    }

    /// A section with its title.
    pub(crate) fn section(
        &self,
        name: impl Into<SharedString>,
        rows: impl IntoIterator<Item = Div>,
    ) -> Div {
        let name = name.into();
        let title = subtitle(name.clone()).pb(px(9.));
        self.mark(name, div().child(title).children(rows))
    }

    /// Like `section`, with a sentence about what it's for.
    pub(crate) fn explained_section(
        &self,
        name: &'static str,
        about: &'static str,
        rows: impl IntoIterator<Item = Div>,
        cx: &App,
    ) -> Div {
        let title = subtitle(name).pb(px(3.));
        let about = widgets::hint(about, cx).pb(px(12.));
        self.mark(name, div().child(title).child(about).children(rows))
    }

    /// Lets the link with this name lead to `content`.
    pub(crate) fn mark(&self, name: impl Into<SharedString>, content: Div) -> Div {
        let (name, sections) = (name.into(), self.clone());
        let marker = canvas(
            move |bounds, _, _| {
                let scroll = &sections.scroll;
                let top = bounds.top() - scroll.bounds().top() - scroll.offset().y - PADDING;
                let mut places = sections.places.borrow_mut();
                if let Some(place) = places.tops.iter_mut().find(|it| it.0 == name) {
                    place.1 = top;
                }
            },
            |_, (), _, _| {},
        );
        content
            .relative()
            .child(marker.absolute().inset_0().size_full())
    }

    /// The links to the sections with these names, in this order.
    pub(crate) fn links(&self, names: Vec<SharedString>, cx: &App) -> Div {
        let mut places = self.places.borrow_mut();
        let old = mem::take(&mut places.tops);
        places.tops = names
            .iter()
            .map(|name| {
                let top = old.iter().find(|it| it.0 == *name).map(|it| it.1);
                (name.clone(), top.unwrap_or_default())
            })
            .collect();
        places.current = places.current.min(names.len().saturating_sub(1));
        let links = names
            .into_iter()
            .enumerate()
            .map(|(index, name)| self.link(index, name, index == places.current, cx));
        div().children(links)
    }

    /// The link to one section.
    fn link(&self, index: usize, name: SharedString, is_current: bool, cx: &App) -> Div {
        let look = look(cx);
        let sections = self.clone();
        let (text, line) = if is_current {
            (look.text, look.green)
        } else {
            (look.quiet_text, look.hairline)
        };
        let link = widgets::row(cx)
            .id(("section", index))
            .h(px(32.))
            .flex_1()
            .min_w_0()
            .ps(px(20.), cx)
            .cursor_pointer()
            .role(Role::Link)
            .aria_label(name.clone())
            .text_color(text)
            .when(is_current, |it| it.font_weight(FontWeight::SEMIBOLD))
            .hover(|it| it.text_color(look.text))
            .on_click(move |_, window, _| {
                let mut places = sections.places.borrow_mut();
                places.current = index;
                let top = places.tops.get(index).map_or(px(0.), |it| it.1);
                sections.scroll.set_offset(point(px(0.), -top));
                window.refresh();
            })
            .child(div().truncate().child(full_text(name)));
        widgets::row(cx)
            .ps(px(20.), cx)
            .h(px(32.))
            .child(div().w(px(2.)).h_full().flex_none().bg(line))
            .child(link)
    }
}
