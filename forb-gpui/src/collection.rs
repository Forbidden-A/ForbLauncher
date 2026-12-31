//! Adding everything from a collection on Modrinth.

use forb_core::{Collection, Forb, ForbResult, InstanceId};
use gpui_kit::{
    component::{
        WindowExt,
        button::{Button, ButtonVariants},
        spinner::Spinner,
    },
    *,
};

use crate::{
    full_text::full_text,
    store::Store,
    texts::texts,
    theme::{look, text_size},
    ui, widgets,
};

struct CollectionView {
    id: InstanceId,
    /// `None` until it's there.
    found: Option<ForbResult<Collection>>,
    _loading: Task<()>,
}

/// Asks for the link of a collection, then shows it.
pub(crate) fn ask(id: &InstanceId, window: &mut Window, cx: &mut App) {
    let id = id.clone();
    let texts = texts(cx);
    ui::ask_text(
        texts.add_collection,
        Some(texts.collection_hint.into()),
        "",
        texts.next,
        move |link, window, cx| {
            let id = id.clone();
            // The dialog that asks has to close first.
            window.defer(cx, move |window, cx| show(id, link, window, cx));
        },
        window,
        cx,
    );
}

/// Shows what's in the collection that `link` leads to, and offers to add it.
pub(crate) fn show(id: InstanceId, link: String, window: &mut Window, cx: &mut App) {
    let forb = Store::forb(cx);
    let view = cx.new(|cx: &mut Context<CollectionView>| {
        let loading = ui::run(
            cx,
            async move { forb.collection_from_link(&link).await },
            |this, found, _| this.found = Some(found),
        );
        CollectionView {
            id,
            found: None,
            _loading: loading,
        }
    });
    window.open_dialog(cx, move |dialog, _, cx| {
        let found = view.read(cx).found.as_ref();
        let name = found.and_then(|it| Some(it.as_ref().ok()?.name.clone()));
        let title = name.unwrap_or_else(|| texts(cx).add_collection.into());
        ui::framed(dialog, title, px(520.), cx).child(view.clone())
    });
}

impl CollectionView {
    /// The buttons that add the collection or close the dialog.
    fn buttons(&self, collection: &Collection, cx: &App) -> Div {
        let texts = texts(cx);
        let (id, wanted) = (self.id.clone(), collection.clone());
        let add = Button::new("add-collection")
            .primary()
            .label(texts.add_everything)
            .on_click(move |_, window, cx| {
                window.close_dialog(cx);
                let (id, wanted) = (id.clone(), wanted.clone());
                Store::global(cx).update(cx, |store, cx| store.install_collection(&id, wanted, cx));
            });
        let (kept, name) = (collection.clone(), collection.name.clone());
        let keep = Button::new("keep-collection")
            .label(texts.save_as_kit)
            .on_click(move |_, window, cx| {
                window.close_dialog(cx);
                let kept = kept.clone();
                let work = move |forb: Forb, replace| {
                    let kept = kept.clone();
                    async move { forb.save_collection(&kept, replace).await }
                };
                ui::save_kit(name.clone(), work, window, cx);
            });
        widgets::row(cx)
            .justify_end()
            .gap(px(8.))
            .child(keep)
            .child(add)
    }
}

impl Render for CollectionView {
    /// Draws the field for the link, and what's in the collection.
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let texts = texts(cx);
        let page = div()
            .py(px(8.))
            .flex()
            .flex_col()
            .gap(px(12.))
            .text_size(text_size(13.));
        let collection = match &self.found {
            None => return page.child(Spinner::new()),
            Some(Err(error)) => {
                return page.child(widgets::paragraph(texts.error(error), cx));
            }
            Some(Ok(collection)) => collection,
        };

        let description = collection
            .description
            .clone()
            .map(|it| widgets::paragraph(it, cx));
        let page = page.children(description);
        if collection.projects.is_empty() {
            return page.child(widgets::paragraph(texts.empty_collection, cx));
        }
        let rows = collection.projects.iter().map(|project| {
            div()
                .py(px(6.))
                .border_b_1()
                .border_color(look(cx).hairline)
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .truncate()
                        .child(full_text(project.name.clone())),
                )
                .child(widgets::note(project.summary.clone(), cx).truncate())
        });
        let height = (widgets::content_size(window).height - px(360.)).min(px(360.));
        let rows = div()
            .id("collection")
            .max_h(height)
            .overflow_y_scroll()
            .children(rows);
        let hint = widgets::hint(texts.collection_details, cx);
        page.child(rows)
            .child(hint)
            .child(self.buttons(collection, cx))
    }
}
