//! A dialog with the mods that others need and that aren't there.

use forb_core::{ForbResult, InstanceId, Project};
use gpui_kit::{
    component::{
        WindowExt,
        button::{Button, ButtonVariants},
        spinner::Spinner,
    },
    *,
};

use crate::{store::Store, texts::texts, ui, widgets};

struct Missing {
    id: InstanceId,
    found: Option<ForbResult<Vec<Project>>>,
    _loading: Task<()>,
}

/// Shows the dialog for an instance.
pub(crate) fn show(id: &InstanceId, window: &mut Window, cx: &mut App) {
    let forb = Store::forb(cx);
    let id = id.clone();
    let view = cx.new(|cx: &mut Context<Missing>| {
        let found = {
            let id = id.clone();
            async move { forb.missing_projects(&id).await }
        };
        let loading = ui::run(cx, found, |this, found, _| this.found = Some(found));
        Missing {
            id,
            found: None,
            _loading: loading,
        }
    });
    ui::show_view(texts(cx).get_missing, px(480.), view, window, cx);
}

impl Render for Missing {
    /// Draws the missing mods, with a button that installs each.
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let texts = texts(cx);
        let page = div().py(px(8.)).flex().flex_col().gap(px(10.));
        let projects = match &self.found {
            None => return page.child(Spinner::new()),
            Some(Err(error)) => {
                return page.child(widgets::paragraph(texts.error(error), cx));
            }
            Some(Ok(projects)) if projects.is_empty() => {
                return page.child(widgets::paragraph(texts.nothing_missing, cx));
            }
            Some(Ok(projects)) => projects.clone(),
        };

        let rows: Vec<_> = projects
            .iter()
            .map(|project| {
                div()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(project.name.clone()),
                    )
                    .child(widgets::note(project.summary.clone(), cx).truncate())
            })
            .collect();
        let id = self.id.clone();
        let install = Button::new("install-missing")
            .primary()
            .label(texts.install)
            .on_click(move |_, window, cx| {
                window.close_dialog(cx);
                Store::global(cx).update(cx, |store, cx| {
                    for project in projects.clone() {
                        store.install(project, None, Some(id.clone()), None, cx);
                    }
                });
            });
        page.children(rows)
            .child(widgets::row(cx).justify_end().child(install))
    }
}
