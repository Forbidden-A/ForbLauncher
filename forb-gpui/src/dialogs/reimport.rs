//! A dialog that updates an instance from the one it was imported from.

use forb_core::{ImportableInstance, InstanceId};
use gpui_kit::{
    component::{WindowExt, button::Button, spinner::Spinner},
    *,
};

use crate::{store::Store, texts::texts, theme::look, ui, widgets};

/// The dialog with the instances of other launchers.
struct Reimport {
    id: InstanceId,
    name: String,
    found: Option<Vec<ImportableInstance>>,
    _loading: Task<()>,
}

/// Shows the instances of other launchers to choose from.
pub(crate) fn show(id: &InstanceId, window: &mut Window, cx: &mut App) {
    let store = Store::global(cx).read(cx);
    let Some(instance) = store.instances.get(id) else {
        return;
    };
    let (forb, id, name) = (store.forb.clone(), id.clone(), instance.name.clone());
    let view = cx.new(|cx: &mut Context<Reimport>| {
        let all = async move { forb.all_importable().await };
        let loading = ui::run(cx, all, |this, mut all, _| {
            all.retain(|it| it.problem.is_none());
            // Most likely, it still has the same name.
            all.sort_by_key(|it| it.name != this.name);
            this.found = Some(all);
        });
        Reimport {
            id,
            name,
            found: None,
            _loading: loading,
        }
    });
    ui::show_view(texts(cx).instance.reimport, px(520.), view, window, cx);
}

/// Asks before the files of the instance are replaced.
fn ask(id: InstanceId, from: ImportableInstance, window: &mut Window, cx: &mut App) {
    let texts = texts(cx);
    ui::confirm(
        (texts.instance.reimport_question)(&from.name),
        texts.instance.reimport_details,
        texts.instance.reimport,
        ui::Risk::Dangerous,
        move |window, cx| {
            window.close_all_dialogs(cx);
            let (id, launcher, folder) = (id.clone(), from.launcher, from.folder.clone());
            ui::run_command_and_say(
                texts.instance.reimported,
                move |forb| async move { forb.reimport_instance(&id, launcher, &folder).await },
                cx,
            );
        },
        window,
        cx,
    );
}

impl Render for Reimport {
    /// Draws the instances to choose from.
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let texts = texts(cx);
        let page = div().py(px(8.)).flex().flex_col().gap(px(10.));
        let Some(found) = &self.found else {
            return page.child(Spinner::new());
        };
        if found.is_empty() {
            return page.child(widgets::paragraph(texts.common.nothing_to_import, cx));
        }

        let rows = found.iter().enumerate().map(|(index, it)| {
            let (id, from) = (self.id.clone(), it.clone());
            let choose = Button::new(("reimport", index))
                .label(texts.instance.reimport)
                .on_click(move |_, window, cx| ask(id.clone(), from.clone(), window, cx));
            let version = texts.version_line(&it.version_id, it.loader.as_ref());
            let version = format!("{} · {version}", it.launcher);
            let about = widgets::two_lines(it.name.clone(), version, cx);
            widgets::row(cx)
                .flex_none()
                .gap(px(16.))
                .py(px(10.))
                .border_t_1()
                .border_color(look(cx).hairline)
                .child(about)
                .child(choose)
        });
        let rows = div()
            .id("reimport-rows")
            .max_h(ui::dialog_height(window))
            .overflow_y_scroll()
            .children(rows);
        page.child(widgets::paragraph(texts.instance.reimport_hint, cx))
            .child(rows)
    }
}
