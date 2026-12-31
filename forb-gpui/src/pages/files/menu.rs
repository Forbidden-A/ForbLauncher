//! The menu above the list.

use forb_core::{AddedPack, FileKind, InstanceContent, InstanceId, ModProblem, ModSort};
use gpui_kit::{component::menu::PopupMenu, *};

use super::FilesPage;
use crate::{
    added_packs, bad_mod, collection, missing,
    store::Store,
    suggestions,
    texts::{Texts, texts},
    ui,
};

impl FilesPage {
    /// The menu with everything else for mods, which other panels don't have.
    pub(super) fn menu(
        &self,
        content: &InstanceContent,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        // Everything else needs mods.
        if self.kind != FileKind::Mod {
            return None;
        }
        let (view, id, sort) = (cx.weak_entity(), self.id.clone(), self.view.sort);
        let is_searching = self.is_searching(cx);
        let mut problems = content.mods.iter().flat_map(|it| &it.problems);
        let has_missing = problems.any(|it| matches!(it, ModProblem::Missing(_)));
        let packs = content.added_packs.clone();
        let menu = ui::more_menu("files-menu", None, cx, move |menu, window, cx| {
            let texts = texts(cx);
            let mut menu = menu;
            if has_missing {
                menu = menu.item(ui::asking_item(
                    texts.common.get_missing,
                    &id,
                    missing::show,
                ));
            }
            let bad_mod = ui::asking_item(texts.common.find_bad_mod, &id, bad_mod::ask_to_search);
            let listed = id.clone();
            let list = ui::store_item(texts.files.copy_mod_list, move |store, cx| {
                let id = listed.clone();
                store.run_command_then(
                    cx,
                    move |forb| async move { forb.mod_list(&id).await },
                    |_, list: String, cx| ui::copy_text(list, cx),
                );
            });
            menu = menu
                .item(ui::asking_item(
                    texts.files.suggestions,
                    &id,
                    suggestions::show,
                ))
                .item(ui::asking_item(
                    texts.common.add_collection,
                    &id,
                    collection::ask,
                ))
                .item(ui::asking_item(texts.files.add_pack, &id, added_packs::ask))
                .item(bad_mod.disabled(is_searching))
                .item(list);
            for pack in packs.iter().cloned() {
                let id = id.clone();
                menu = menu.submenu(pack.name.clone(), window, cx, move |menu, _, _| {
                    pack_menu(menu, &id, &pack, texts)
                });
            }
            let menu = menu.separator().label(texts.common.sort_by);
            ModSort::ALL.into_iter().fold(menu, |menu, way| {
                let view = view.clone();
                let item = ui::item(texts.mod_sort(way), move |_, cx| {
                    let _ = view.update(cx, |this, cx| {
                        this.view.sort = way;
                        cx.notify();
                    });
                });
                menu.item(item.checked(way == sort))
            })
        });
        Some(menu)
    }
}

/// What can be done with a modpack that was added to an instance.
fn pack_menu(menu: PopupMenu, id: &InstanceId, pack: &AddedPack, texts: &Texts) -> PopupMenu {
    let on = pack.on;
    let (switched, removed) = (
        (id.clone(), pack.name.clone()),
        (id.clone(), pack.name.clone()),
    );
    let switch = ui::store_item(texts.files.pack_on, move |store, cx| {
        let (id, name) = switched.clone();
        store.run_file_command(cx, move |forb| async move {
            forb.switch_added_pack(&id, &name, !on).await
        });
    });
    let remove = ui::item(texts.common.remove, move |window, cx| {
        let (id, name) = removed.clone();
        let asked = name.clone();
        let work = move |_: &mut Window, cx: &mut App| {
            Store::global(cx).update(cx, |store, cx| {
                let (id, name) = (id.clone(), name.clone());
                store.run_file_command(cx, move |forb| async move {
                    forb.remove_added_pack(&id, &name).await
                });
            });
        };
        ui::ask_to_remove(&asked, work, window, cx);
    });
    menu.item(switch.checked(on)).item(remove.danger())
}
