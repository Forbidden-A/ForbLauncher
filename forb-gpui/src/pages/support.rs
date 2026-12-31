//! The page with the ways to support creators.

use std::sync::Arc;

use forb_core::{ForbResult, SupportLinks};
use gpui_kit::{
    component::{
        Sizable,
        button::{Button, ButtonVariants},
        spinner::Spinner,
    },
    *,
};

use crate::{store::Store, texts::texts, theme::look, ui, widgets};

/// Where to support the creators of what the player plays with.
pub(crate) struct SupportPage {
    store: Entity<Store>,
    found: Option<ForbResult<Arc<[SupportLinks]>>>,
    _loading: Task<()>,
}

impl SupportPage {
    /// Creates the page and loads the links.
    pub(crate) fn new(store: &Entity<Store>, cx: &mut Context<Self>) -> Self {
        let mut page = Self {
            store: store.clone(),
            found: None,
            _loading: Task::ready(()),
        };
        page.load(cx);
        page
    }

    /// Loads the links again.
    fn load(&mut self, cx: &mut Context<Self>) {
        self.found = None;
        let forb = self.store.read(cx).forb.clone();
        self._loading = ui::run(
            cx,
            async move { forb.support_links().await },
            |this, found, _| this.found = Some(found.map(Into::into)),
        );
        cx.notify();
    }
}

impl Render for SupportPage {
    /// Draws the creators and their links.
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let texts = texts(cx);
        let quiet = |text: String| widgets::quiet(text, cx).into_any_element();
        let body = match &self.found {
            None => Spinner::new().into_any_element(),
            Some(Err(error)) => {
                let again = cx.listener(|this, _: &ClickEvent, _, cx| this.load(cx));
                widgets::failed(texts.error(error), again, cx).into_any_element()
            }
            Some(Ok(found)) if found.is_empty() => quiet(texts.news.support_none.into()),
            Some(Ok(found)) => {
                let rows = found
                    .iter()
                    .enumerate()
                    .map(|(index, it)| row(index, it, cx));
                div()
                    .child(quiet(texts.news.support_hint.into()))
                    .child(div().pt(px(16.)).children(rows))
                    .into_any_element()
            }
        };
        let header = widgets::header(texts.common.support_creators, cx);
        widgets::page("support", header, widgets::narrow(px(760.), body, cx), cx)
    }
}

/// One project, with its links and how long it was played.
fn row(index: usize, found: &SupportLinks, cx: &App) -> Div {
    let page = found.project.page.clone();
    let name = Button::new(("support-page", index))
        .link()
        .label(found.project.name.clone())
        .on_click(move |_, _, cx| cx.open_url(&page));
    let played = (!found.played.is_zero())
        .then(|| widgets::note((texts(cx).common.duration)(found.played), cx).flex_none());
    let links = found.links.iter().enumerate().map(|(number, address)| {
        let (host, address) = (forb_texts::host_of(address), address.clone());
        Button::new(SharedString::from(format!("support-{index}-{number}")))
            .small()
            .label(host)
            .on_click(move |_, _, cx| cx.open_url(&address))
    });
    widgets::row(cx)
        .gap(px(12.))
        .py(px(10.))
        .border_b_1()
        .border_color(look(cx).hairline)
        .child(widgets::row(cx).flex_1().min_w_0().child(name))
        .children(played)
        .child(widgets::row(cx).flex_none().gap(px(6.)).children(links))
}
