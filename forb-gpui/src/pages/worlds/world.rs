//! Worlds, with their backups and data packs.

use forb_core::{
    Day, FileKind, Forb, ForbResult, GameMode, InstanceId, PlayState, StartIn, WhereTo, World,
    WorldBackup,
};
use gpui_kit::{
    component::{Disableable, Icon, IconName, menu::PopupMenuItem, tooltip::Tooltip},
    *,
};

use super::PlacesPage;
use crate::{
    full_text::full_text,
    icons,
    store::Store,
    texts::{Texts, texts},
    theme::look,
    ui::{self, Wanted, on_store},
    widgets,
};

/// How many backups the menu shows.
const SHOWN_BACKUPS: usize = 15;

impl PlacesPage {
    /// One world with its facts and menu.
    pub(super) fn world(&self, index: usize, world: &World, cx: &mut Context<Self>) -> Div {
        let texts = texts(cx);
        let about = mode_and_day(world, texts);
        let pack_count = world.data_packs.len();
        let packs = (pack_count > 0).then(|| format!("{}: {pack_count}", texts.common.data_packs));
        let version = world.version_id.clone();
        let is_newer = self.is_from_newer_version(world, cx);
        let newer = is_newer.then(|| {
            let icon = Icon::new(IconName::TriangleAlert).text_color(look(cx).warning);
            div()
                .id(("newer-world", index))
                .flex_none()
                .child(icon)
                .tooltip(move |window, cx| Tooltip::new(texts.places.newer_world).build(window, cx))
        });
        let more = [version, packs].into_iter().flatten();
        // Small panels have no space for more.
        let more = more.filter(|_| self.is_roomy());
        let key = world.icon.as_ref().map(|it| it.display().to_string());
        let (id, folder) = (self.id.clone(), world.folder.clone());
        let is_ready = self.store.read(cx).play_state(&id) == PlayState::Ready;
        let play = widgets::icon_button(
            ("play-world", index),
            icons::play(),
            if self.starts_in_worlds {
                texts.places.play_world
            } else {
                texts.places.no_old_worlds
            },
            px(30.),
        )
        .disabled(!is_ready || !self.starts_in_worlds)
        .on_click(on_store(move |store, cx| {
            store.play_in(&id, StartIn::World(folder.clone()), cx);
        }));
        widgets::list_row(cx)
            .child(self.icon(&key.unwrap_or_default(), &world.name, cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(full_text(world.name.clone())),
                    )
                    .child(widgets::facts([about].into_iter().chain(more), cx)),
            )
            .children(newer)
            .child(self.world_menu(index, world, cx))
            .child(play)
    }

    /// Whether the world was played in a newer Minecraft than the instance's, which can
    /// damage it.
    fn is_from_newer_version(&self, world: &World, cx: &App) -> bool {
        let store = self.store.read(cx);
        let (Some(versions), Some(instance), Some(version)) = (
            &store.making.versions,
            store.instances.get(&self.id),
            &world.version_id,
        ) else {
            return false;
        };
        versions.is_newer(version, &instance.version_id)
    }

    /// The menu of a world.
    fn world_menu(
        &self,
        index: usize,
        world: &World,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let instance = self.store.read(cx).instances.get(&self.id);
        let saves = instance.map(|it| it.minecraft_folder().join("saves"));
        let path = saves.map(|it| it.join(&world.folder));
        let files = WorldFiles {
            id: self.id.clone(),
            folder: world.folder.clone(),
        };
        let (world, title) = (world.clone(), world.name.clone());
        ui::more_menu(
            ("world-menu", index),
            Some(&title),
            cx,
            move |mut menu, window, cx| {
                let texts = texts(cx);
                if let Some(path) = path.clone() {
                    menu = menu.item(ui::item(texts.places.show_folder, move |_, cx| {
                        cx.open_with_system(&path);
                    }));
                }
                if let Some(seed) = world.seed {
                    menu = menu.item(ui::item(texts.places.copy_seed, move |_, cx| {
                        ui::copy_text(seed.to_string(), cx);
                    }));
                }
                let saved = files.clone();
                let back_up = ui::item(texts.places.back_up, move |_, cx| {
                    let it = saved.clone();
                    let work =
                        |forb: Forb| async move { forb.back_up_world(&it.id, &it.folder).await };
                    ui::run_command_and_say(texts.places.world_backed_up, work, cx);
                });
                menu = menu.separator().item(back_up);
                if !world.backups.is_empty() {
                    let (files, backups) = (files.clone(), world.backups.clone());
                    menu = menu.submenu(texts.places.restore, window, cx, move |menu, _, cx| {
                        let newest = backups.iter().take(SHOWN_BACKUPS);
                        newest.fold(menu, |menu, it| menu.item(files.restore_item(it, cx)))
                    });
                }
                if !world.data_packs.is_empty() {
                    let (files, packs) = (files.clone(), world.data_packs.clone());
                    menu = menu.submenu(texts.common.data_packs, window, cx, move |menu, _, _| {
                        packs.iter().fold(menu, |menu, pack| {
                            let (path, on) = (pack.path.clone(), pack.on);
                            let switch = files.item(pack.name.clone(), move |forb, files| {
                                let path = path.clone();
                                async move { forb.switch_file(&files.id, &path, !on).await }
                            });
                            menu.item(switch.checked(on))
                        })
                    });
                }
                let name = (texts.common.copy_of)(&world.name);
                let copy = files.item(texts.common.duplicate, move |forb, files| {
                    let name = name.clone();
                    async move { forb.copy_world(&files.id, &files.folder, &name).await }
                });
                menu = menu
                    .item(files.add_pack_item(texts))
                    .separator()
                    .item(files.rename_item(&world.name, texts))
                    .item(copy);
                if world.icon.is_some() {
                    let reset = files.item(texts.places.reset_icon, |forb, files| async move {
                        forb.reset_world_icon(&files.id, &files.folder).await
                    });
                    menu = menu.item(reset);
                }
                menu.item(files.delete_item(&world.name, texts))
            },
        )
    }
}

/// How a world is played and when it was last, or that Forb can't read its file.
fn mode_and_day(world: &World, texts: &Texts) -> String {
    let mode = match world.mode {
        _ if world.hardcore => Some(texts.places.hardcore),
        Some(GameMode::Survival) => Some(texts.places.survival),
        Some(GameMode::Creative) => Some(texts.places.creative),
        Some(GameMode::Adventure) => Some(texts.places.adventure),
        Some(GameMode::Spectator) => Some(texts.places.spectator),
        None => None,
    };
    let day = Day::of(world.last_played);
    match mode {
        Some(mode) => (texts.places.world_facts)(mode, day),
        None if world.is_broken => format!(
            "{} · {}",
            texts.common.world_broken,
            (texts.common.day)(day)
        ),
        None => (texts.common.day)(day),
    }
}

/// The files of one world, for the items of its menu.
#[derive(Clone)]
struct WorldFiles {
    id: InstanceId,
    folder: String,
}

impl WorldFiles {
    /// Runs `work` with the files, and shows what changed.
    fn change<T: Send + 'static, F>(&self, cx: &mut App, work: impl FnOnce(Forb, Self) -> F)
    where
        F: Future<Output = ForbResult<T>> + Send + 'static,
    {
        Store::global(cx).update(cx, |store, cx| {
            store.run_file_command(cx, |forb| work(forb, self.clone()));
        });
    }

    /// An item that does something with the files.
    fn item<T: Send + 'static, F>(
        &self,
        label: impl Into<SharedString>,
        work: impl Fn(Forb, Self) -> F + 'static,
    ) -> PopupMenuItem
    where
        F: Future<Output = ForbResult<T>> + Send + 'static,
    {
        let files = self.clone();
        ui::item(label, move |_, cx| files.change(cx, &work))
    }

    /// "3 h ago", which puts the world back as it was then.
    fn restore_item(&self, backup: &WorldBackup, cx: &App) -> PopupMenuItem {
        let texts = texts(cx);
        let (files, backup) = (self.clone(), backup.clone());
        let ago = (texts.common.ago)(widgets::since(backup.made_at));
        let label = format!("{ago} · {}", texts.disk_size(backup.size));
        ui::item(label, move |window, cx| {
            let (files, backup) = (files.clone(), backup.clone());
            ui::confirm(
                texts.places.restore_question,
                texts.places.restore_details,
                texts.places.restore,
                ui::Risk::Dangerous,
                move |_, cx| {
                    let (it, backup) = (files.clone(), backup.clone());
                    let work = |forb: Forb| async move {
                        forb.restore_world(&it.id, &it.folder, &backup).await
                    };
                    ui::run_command_and_say(texts.places.world_restored, work, cx);
                },
                window,
                cx,
            );
        })
    }

    /// The menu item that adds data packs from files.
    fn add_pack_item(&self, texts: &'static Texts) -> PopupMenuItem {
        let files = self.clone();
        ui::item(texts.places.add_data_pack, move |_, cx| {
            let files = files.clone();
            Store::global(cx).update(cx, |_, cx| {
                ui::choose(Wanted::Anything, cx, move |store, paths, cx| {
                    let work = |forb: Forb| async move {
                        let to = WhereTo {
                            kind: Some(FileKind::DataPack),
                            world: Some(files.folder),
                        };
                        for path in paths {
                            forb.add_file(&files.id, &path, &to).await?;
                        }
                        Ok(())
                    };
                    store.run_command_then(cx, work, |store, (), cx| {
                        store.files_changed(cx);
                        ui::say(texts.places.data_pack_added, cx);
                    });
                });
            });
        })
    }

    /// The menu item that renames the world.
    fn rename_item(&self, name: &str, texts: &'static Texts) -> PopupMenuItem {
        let (files, name) = (self.clone(), name.to_owned());
        ui::item(texts.common.rename, move |window, cx| {
            let files = files.clone();
            ui::ask_text(
                texts.common.rename,
                None,
                &name,
                texts.common.rename,
                move |name, _, cx| {
                    files.change(cx, |forb, files| async move {
                        forb.rename_world(&files.id, &files.folder, &name).await
                    });
                },
                window,
                cx,
            );
        })
    }

    /// The menu item that moves the world to the Trash.
    fn delete_item(&self, name: &str, texts: &'static Texts) -> PopupMenuItem {
        let (files, name) = (self.clone(), name.to_owned());
        ui::item(texts.common.move_to_trash, move |window, cx| {
            let files = files.clone();
            ui::confirm(
                (texts.common.delete_question)(&name),
                texts.places.delete_world_details,
                texts.common.move_to_trash,
                ui::Risk::Dangerous,
                move |_, cx| {
                    files.change(cx, |forb, files| async move {
                        forb.delete_world(&files.id, &files.folder).await
                    });
                },
                window,
                cx,
            );
        })
        .danger()
    }
}
