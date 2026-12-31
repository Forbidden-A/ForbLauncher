//! A dialog with projects that the mods of an instance work better with.

use std::collections::HashSet;

use forb_core::{ForbResult, InstanceId, Suggested};
use gpui_kit::{
    component::{
        Disableable, Sizable, WindowExt,
        button::{Button, ButtonVariants},
        spinner::Spinner,
    },
    *,
};

use crate::{store::Store, texts::texts, theme::look, ui, widgets};

struct Suggestions {
    id: InstanceId,
    found: Option<ForbResult<Vec<Suggested>>>,
    /// The places of the ones that the player wanted.
    chosen: HashSet<usize>,
    _loading: Task<()>,
}

/// Shows the dialog for an instance.
pub(crate) fn show(id: &InstanceId, window: &mut Window, cx: &mut App) {
    let forb = Store::forb(cx);
    let id = id.clone();
    let view = cx.new(|cx: &mut Context<Suggestions>| {
        let found = {
            let id = id.clone();
            async move { forb.suggested_projects(&id).await }
        };
        let loading = ui::run(cx, found, |this, found, _| this.found = Some(found));
        Suggestions {
            id,
            found: None,
            chosen: HashSet::new(),
            _loading: loading,
        }
    });
    let title = texts(cx).suggestions;
    window.open_dialog(cx, move |dialog, window, cx| {
        let body = div()
            .id("suggestions")
            .max_h(ui::dialog_height(window))
            .overflow_y_scroll();
        ui::framed(dialog, title, px(560.), cx).child(body.child(view.clone()))
    });
}

impl Suggestions {
    /// One project, with a button that installs it.
    fn row(&self, index: usize, found: &Suggested, cx: &mut Context<Self>) -> Div {
        let texts = texts(cx);
        let is_chosen = self.chosen.contains(&index);
        let project = found.project.clone();
        let install = Button::new(("install-suggested", index))
            .small()
            .label(texts.install)
            .disabled(is_chosen)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.chosen.insert(index);
                let (id, project) = (this.id.clone(), project.clone());
                Store::global(cx).update(cx, |store, cx| {
                    store.install(project, None, Some(id), None, cx);
                });
                cx.notify();
            }));
        let page = found.project.page.clone();
        let name = Button::new(("suggested-page", index))
            .link()
            .label(found.project.name.clone())
            .on_click(move |_, _, cx| cx.open_url(&page));
        widgets::row(cx)
            .gap(px(16.))
            .py(px(10.))
            .border_b_1()
            .border_color(look(cx).hairline)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(widgets::row(cx).child(name))
                    .child(widgets::note(found.project.summary.clone(), cx).truncate())
                    .child(
                        widgets::note((texts.suggested_by)(&found.by.join(", ")), cx).truncate(),
                    ),
            )
            .child(install)
    }
}

impl Render for Suggestions {
    /// Draws the suggested projects.
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let texts = texts(cx);
        let page = div().py(px(8.)).flex().flex_col();
        let found = match &self.found {
            None => return page.child(Spinner::new()),
            Some(Err(error)) => {
                return page.child(widgets::paragraph(texts.error(error), cx));
            }
            Some(Ok(found)) if found.is_empty() => {
                return page.child(widgets::paragraph(texts.no_suggestions, cx));
            }
            Some(Ok(found)) => found.clone(),
        };
        let rows: Vec<_> = found
            .iter()
            .enumerate()
            .map(|(index, it)| self.row(index, it, cx))
            .collect();
        page.child(widgets::hint(texts.suggestions_hint, cx).pb(px(8.)))
            .children(rows)
    }
}
