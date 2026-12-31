//! Adding a modpack to an instance that keeps its own mods.

use forb_core::{ForbError, InstanceId, ProjectKind};
use gpui_kit::*;

use crate::{store::Store, texts::texts, ui, versions};

/// Asks for the link of a modpack, then for its version.
pub(crate) fn ask(id: &InstanceId, window: &mut Window, cx: &mut App) {
    let id = id.clone();
    let texts = texts(cx);
    ui::ask_text(
        texts.files.add_pack,
        Some(texts.files.pack_link_hint.into()),
        "",
        texts.common.next,
        move |link, window, cx| {
            let id = id.clone();
            let forb = Store::forb(cx);
            let found = async move { forb.project_from_link(&link).await };
            ui::run_in(window, cx, found, move |found, window, cx| match found {
                Ok((project, _)) if project.kind == ProjectKind::Modpack => {
                    versions::show_to_add(&id, project, window, cx);
                }
                Ok((project, _)) => ui::show_problem(ForbError::NotAProject(project.page), cx),
                Err(error) => ui::show_problem(error, cx),
            });
        },
        window,
        cx,
    );
}
