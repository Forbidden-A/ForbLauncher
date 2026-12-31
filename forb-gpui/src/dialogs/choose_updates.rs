//! A dialog with updates to choose from, and what's new in each one.

use std::{collections::HashSet, iter};

use forb_core::{ForbResult, InstalledProject, InstanceId, LauncherSwitch, PageText, Update};
use gpui_kit::{
    component::{
        Disableable, Sizable, WindowExt,
        button::{Button, ButtonVariants},
        checkbox::Checkbox,
    },
    *,
};

use crate::{
    dialogs,
    full_text::full_text,
    store::Store,
    texts::texts,
    theme::{RADIUS, look},
    ui, widgets,
};

/// The dialog with the updates.
struct Updates {
    id: InstanceId,
    updates: Vec<Update>,
    /// The paths of the files that get an update.
    chosen: HashSet<String>,
    /// The one whose changes are shown.
    open: Option<usize>,
    changelog: Option<ForbResult<PageText>>,
    _changelog: Task<()>,
}

/// Shows the dialog with `updates`, all of them chosen.
pub(crate) fn show(id: &InstanceId, updates: Vec<Update>, window: &mut Window, cx: &mut App) {
    let title = (texts(cx).files.update_mods)(updates.len());
    let view = cx.new(|_| Updates {
        id: id.clone(),
        chosen: updates.iter().map(|it| it.path.clone()).collect(),
        updates,
        open: None,
        changelog: None,
        _changelog: Task::ready(()),
    });
    window.open_dialog(cx, move |dialog, window, cx| {
        let height = ui::dialog_height(window);
        ui::framed(dialog, title.clone(), px(620.), cx)
            .child(div().max_h(height).child(view.clone()))
    });
}

impl Updates {
    /// Shows what's new in an update, or hides it again.
    fn toggle_changes(&mut self, index: usize, cx: &mut Context<Self>) {
        cx.notify();
        if self.open == Some(index) {
            self.open = None;
            return;
        }
        self.open = Some(index);
        self.changelog = None;
        let update = &self.updates[index];
        let version = InstalledProject {
            version: update.version().id.clone(),
            ..update.installed.clone()
        };
        self._changelog = dialogs::project_versions::load_changelog(
            version,
            |this: &mut Self, text| this.changelog = Some(text),
            cx,
        );
    }

    /// One update, with a checkbox and what's new in it.
    fn row(&self, index: usize, update: &Update, cx: &mut Context<Self>) -> Div {
        let texts = texts(cx);
        let path = update.path.clone();
        let name = path.rsplit('/').next().unwrap_or(&path).to_owned();
        let is_open = self.open == Some(index);
        let choose = Checkbox::new(("choose-update", index))
            .checked(self.chosen.contains(&path))
            .accessibility_label(name.clone())
            .on_change(cx.listener(move |this, on: &bool, _, cx| {
                ui::choose_or_not(&mut this.chosen, path.clone(), *on);
                cx.notify();
            }));
        let changes = Button::new(("update-changes", index))
            .ghost()
            .xsmall()
            .label(texts.common.whats_new)
            .on_click(cx.listener(move |this, _, _, cx| this.toggle_changes(index, cx)));
        let version = update.version();
        let ago = version
            .released
            .map(|it| (texts.common.ago)(widgets::since(it)));
        let line = widgets::row(cx)
            .py(px(8.))
            .gap(px(12.))
            .child(choose)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().child(full_text(name)))
                    .child(widgets::facts(
                        iter::once(version.name.clone()).chain(ago),
                        cx,
                    )),
            )
            .child(changes);
        let text = is_open.then(|| {
            let id = &version.id;
            let text = dialogs::project_versions::changelog(id, self.changelog.as_ref(), cx);
            div()
                .id("update-changelog")
                .max_h(px(220.))
                .overflow_y_scroll()
                .mb(px(10.))
                .p(px(12.))
                .rounded(RADIUS)
                .bg(look(cx).well)
                .child(text)
        });
        div()
            .border_b_1()
            .border_color(look(cx).hairline)
            .child(line)
            .children(text)
    }
}

impl Render for Updates {
    /// Draws the updates, and the button that installs the chosen ones.
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let texts = texts(cx);
        let updates = self.updates.clone();
        let rows: Vec<_> = updates
            .iter()
            .enumerate()
            .map(|(index, update)| self.row(index, update, cx))
            .collect();
        let settings = &Store::global(cx).read(cx).settings.launcher;
        let backs_up = settings.is_on(LauncherSwitch::WorldBackups);
        let hint = backs_up.then(|| widgets::note(texts.files.worlds_backed_up, cx));
        let install = Button::new("install-updates")
            .primary()
            .label((texts.files.update_mods)(self.chosen.len()))
            .disabled(self.chosen.is_empty())
            .on_click(cx.listener(|this, _, window, cx| {
                let chosen: Vec<_> = this
                    .updates
                    .iter()
                    .filter(|it| this.chosen.contains(&it.path))
                    .cloned()
                    .collect();
                let id = this.id.clone();
                window.close_dialog(cx);
                Store::global(cx).update(cx, |store, cx| {
                    store.install_updates(&id, chosen, cx);
                });
            }));
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(
                div()
                    .id("update-list")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .children(rows),
            )
            .child(
                widgets::row(cx)
                    .flex_none()
                    .gap(px(12.))
                    .child(div().flex_1().children(hint))
                    .child(install),
            )
    }
}
