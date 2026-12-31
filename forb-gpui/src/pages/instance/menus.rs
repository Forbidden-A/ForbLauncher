//! Menus, and the questions behind them.

use forb_core::{
    Account, AccountId, Flower, Forb, ForbError, Frame, Instance, InstanceId, PlayOptions,
    PlayState, PreviousPack, Scenery,
};
use gpui_kit::{
    component::{
        IconName, WindowExt,
        menu::{DropdownMenu, PopupMenu, PopupMenuItem},
    },
    *,
};

use super::InstancePage;
use crate::{
    copy_dialog, export_dialog,
    pages::ScreenshotsPage,
    reimport,
    store::{Page, Store},
    texts::{Texts, texts},
    theme::{RADIUS, look},
    ui::{self, Wanted},
    version_dialog, versions,
    widgets::{self, Chunk},
};

/// Where a debugger can connect, like IntelliJ suggests.
const DEBUG_PORT: u16 = 5005;

impl InstancePage {
    /// The button that opens the menu of the instance.
    pub(super) fn menu(&self, instance: &Instance, cx: &App) -> impl IntoElement + use<> {
        let id = instance.id.clone();
        let more = texts(cx).common.more;
        widgets::icon_button("instance-menu", IconName::Ellipsis, more, px(42.))
            .rounded(RADIUS)
            .dropdown_menu(move |menu, window, cx| instance_menu(menu, &id, window, cx))
    }
}

/// Everything that can be done with an instance.
pub(crate) fn instance_menu(
    mut menu: PopupMenu,
    id: &InstanceId,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let texts = texts(cx);
    let store = Store::global(cx).read(cx);
    let Some(instance) = store.instances.get(id).cloned() else {
        return menu;
    };
    let folders = store.instances.groups();
    let has_other_launchers = !store.importing.importable.is_empty();

    if let Some(previous) = instance.previous_pack {
        let name = match previous {
            PreviousPack::Older => texts.instance.undo_pack,
            PreviousPack::Newer => texts.instance.redo_pack,
        };
        menu = menu.item(ui::asking_item(name, id, ask_to_undo_pack));
    }
    let change_version = texts.common.change_version;
    menu = menu.item(ui::asking_item(change_version, id, version_dialog::show));
    if instance.is_modpack {
        let pack_version = texts.instance.pack_version;
        menu = menu.item(ui::asking_item(pack_version, id, change_pack));
    }
    if has_other_launchers {
        menu = menu.item(ui::asking_item(texts.instance.reimport, id, reimport::show));
    }

    let (grouped, group) = (id.clone(), instance.group.clone());
    menu.submenu(
        texts.common.window_look,
        window,
        cx,
        move |menu, window, cx| window_menu(menu, &instance, window, cx),
    )
    .submenu(texts.instance.folder, window, cx, move |menu, _, cx| {
        folder_menu(menu, &grouped, folders.keys(), group.as_deref(), cx)
    })
    .separator()
    .item(ui::asking_item(
        texts.common.duplicate,
        id,
        copy_dialog::show,
    ))
    .item(ui::asking_item(
        texts.common.export,
        id,
        export_dialog::show,
    ))
    .item(ui::asking_item(texts.instance.save_kit, id, ask_for_kit))
    .item(ui::asking_item(
        texts.instance.use_options,
        id,
        |id, _, cx| use_options(id, cx),
    ))
    .item(ui::asking_item(
        texts.instance.make_shortcut,
        id,
        |id, _, cx| make_shortcut(id, cx),
    ))
    .item(ui::asking_item(
        texts.instance.open_server,
        id,
        |id, _, cx| {
            Store::global(cx).update(cx, |store, cx| store.open(Page::Server(id.clone()), cx));
        },
    ))
    .separator()
    .item(ui::asking_item(
        texts.common.open_folder,
        id,
        |id, _, cx| {
            Store::global(cx).update(cx, |store, cx| store.show_folder(id, cx));
        },
    ))
    .item(ui::asking_item(texts.common.move_to_trash, id, ask_to_delete).danger())
}

/// Makes a file that starts the instance, and shows where it is.
fn make_shortcut(id: &InstanceId, cx: &mut App) {
    let id = id.clone();
    Store::global(cx).update(cx, |store, cx| {
        store.run_command_then(
            cx,
            move |forb| async move { forb.make_shortcut(&id).await },
            |_, path, cx| cx.reveal_path(&path),
        );
    });
}

/// The frame, the flower and the picture of an instance's window.
fn window_menu(
    menu: PopupMenu,
    instance: &Instance,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let texts = texts(cx);
    let (id, frame) = (instance.id.clone(), instance.frame);
    let menu = menu.submenu(texts.common.frame, window, cx, move |menu, _, cx| {
        frame_menu(menu, &id, frame, cx)
    });
    let (id, flower) = (instance.id.clone(), instance.flower);
    let menu = menu.submenu(texts.common.flower, window, cx, move |menu, _, cx| {
        flower_menu(menu, &id, flower, cx)
    });
    let id = instance.id.clone();
    let show = move |scenery: Scenery| {
        let id = id.clone();
        move |store: &mut Store, cx: &mut Context<Store>| {
            let (id, scenery) = (id.clone(), scenery.clone());
            store.run_command(cx, move |forb| async move {
                forb.set_scenery(&id, &scenery).await
            });
        }
    };
    let scenery = instance.scenery.clone();
    let shows_icon = scenery == Scenery::Icon && instance.icon.is_some();
    let shows_one = matches!(scenery, Scenery::Screenshot(_));
    let newest = ui::store_item(
        texts.common.newest_screenshot,
        show(Scenery::NewestScreenshot),
    );
    let icon = ui::store_item(texts.common.own_picture, show(Scenery::Icon));
    let one = ui::asking_item(
        texts.instance.choose_screenshot,
        &instance.id,
        choose_screenshot,
    );
    let (chosen, removed) = (instance.id.clone(), instance.id.clone());
    let menu = menu
        .separator()
        .item(newest.checked(!shows_icon && !shows_one))
        .item(one.checked(shows_one))
        .item(icon.checked(shows_icon).disabled(instance.icon.is_none()))
        .separator()
        .item(ui::item(texts.instance.choose_icon, move |_, cx| {
            choose_icon(chosen.clone(), cx);
        }));
    menu.item(
        ui::store_item(texts.instance.remove_icon, move |store, cx| {
            let id = removed.clone();
            store.run_command(cx, |forb| async move { forb.set_icon(&id, None).await });
        })
        .disabled(instance.icon.is_none()),
    )
}

/// The colours for the frame, where `current` is the one it has.
fn frame_menu(menu: PopupMenu, id: &InstanceId, current: Frame, cx: &App) -> PopupMenu {
    let (texts, look) = (texts(cx), look(cx));
    Frame::ALL.into_iter().fold(menu, |menu, frame| {
        let color = look.frame(frame).into();
        let id = id.clone();
        let item = color_item(texts.frame_color(frame), color, None).on_click(move |_, _, cx| {
            let id = id.clone();
            ui::run_command(
                cx,
                move |forb| async move { forb.set_frame(&id, frame).await },
            );
        });
        menu.item(item.checked(frame == current))
    })
}

/// The kinds of flowers, where `current` is the one the instance has.
fn flower_menu(menu: PopupMenu, id: &InstanceId, current: Flower, cx: &App) -> PopupMenu {
    let texts = texts(cx);
    Flower::ALL.into_iter().fold(menu, |menu, flower| {
        let [petals, others] = flower.petals().map(rgb);
        let id = id.clone();
        let name = texts.flower_color(flower);
        let item = color_item(name, petals, Some(others)).on_click(move |_, _, cx| {
            let id = id.clone();
            ui::run_command(
                cx,
                move |forb| async move { forb.set_flower(&id, flower).await },
            );
        });
        menu.item(item.checked(flower == current))
    })
}

/// Lets the player click the screenshot that's in the instance's window from now on.
fn choose_screenshot(id: &InstanceId, window: &mut Window, cx: &mut App) {
    let store = Store::global(cx);
    let view = cx.new(|cx| ScreenshotsPage::to_choose(&store, id.clone(), window, cx));
    let title = texts(cx).instance.choose_screenshot;
    window.open_dialog(cx, move |dialog, window, cx| {
        let height = ui::dialog_height(window);
        ui::framed(dialog, title, px(760.), cx).child(div().h(height).child(view.clone()))
    });
}

/// An item with one or two colours in front of its name.
fn color_item(name: &'static str, color: Rgba, other: Option<Rgba>) -> PopupMenuItem {
    PopupMenuItem::element(move |_, cx| {
        let square = |color| div().size(px(12.)).rounded(px(3.)).bg(color);
        widgets::row(cx)
            .gap(px(8.))
            .child(
                widgets::row(cx)
                    .gap(px(2.))
                    .child(square(color))
                    .children(other.map(square)),
            )
            .child(name)
    })
    .accessibility_label(name)
}

/// The button next to Play with other ways to start the game.
pub(super) fn play_menu(
    instance: &Instance,
    store: &Store,
    chunk: Chunk,
    height: Pixels,
    cx: &App,
) -> impl IntoElement + use<> {
    let id = instance.id.clone();
    let offline = store
        .settings
        .launcher
        .offline_name
        .clone()
        .or(store.player_of(instance).map(str::to_owned))
        .unwrap_or_else(|| "Player".into());
    let player = store.player_of(instance).map(texts(cx).instance.plays_as);
    let chosen = instance.account.clone();
    let accounts = store.accounts.accounts.clone();
    let name = texts(cx).instance.more_ways_to_play;
    widgets::menu_beside("play-menu", name, chunk, height, cx).dropdown_menu(
        move |menu, window, cx| {
            let texts = texts(cx);
            let is_expert = window.modifiers().alt;
            let start = |options: PlayOptions| {
                let id = id.clone();
                move |store: &mut Store, cx: &mut Context<Store>| {
                    store.play_with(&id, options.clone(), cx);
                }
            };
            let (asked, name) = (id.clone(), offline.clone());
            let menu = match &player {
                Some(player) => menu.label(player.clone()),
                None => menu.item(ui::store_item(texts.common.sign_in, Store::go_to_sign_in)),
            };
            let menu = account_items(menu, &id, &accounts, chosen.as_ref(), texts);
            let menu = beside_menu(menu, &id, window, cx).separator();
            let menu = menu
                .item(ui::item(
                    (texts.instance.play_offline)(&offline),
                    move |window, cx| {
                        ask_offline_name(asked.clone(), &name, window, cx);
                    },
                ))
                .item(ui::store_item(
                    texts.instance.play_demo,
                    start(PlayOptions {
                        demo: true,
                        ..PlayOptions::default()
                    }),
                ));
            // Only few players know what that is.
            if !is_expert {
                return menu;
            }
            menu.item(ui::store_item(
                (texts.instance.play_debugger)(DEBUG_PORT),
                start(PlayOptions {
                    debug_port: Some(DEBUG_PORT),
                    ..PlayOptions::default()
                }),
            ))
        },
    )
}

/// Whose account plays the instance, or only the way to the accounts if there's no choice.
fn account_items(
    menu: PopupMenu,
    id: &InstanceId,
    accounts: &[Account],
    chosen: Option<&AccountId>,
    texts: &Texts,
) -> PopupMenu {
    let open = ui::store_item(texts.common.accounts, |store, cx| {
        store.open(Page::Accounts, cx)
    });
    if accounts.len() < 2 {
        return menu.item(open);
    }
    let set = |account: Option<AccountId>| {
        let id = id.clone();
        move |store: &mut Store, cx: &mut Context<Store>| {
            let (id, account) = (id.clone(), account.clone());
            store.run_command(cx, move |forb| async move {
                forb.set_account(&id, account.as_ref()).await
            });
        }
    };
    let default_item =
        ui::store_item(texts.instance.default_account, set(None)).checked(chosen.is_none());
    let menu = accounts
        .iter()
        .fold(menu.item(default_item), |menu, account| {
            let item = ui::account_item(account, set(Some(account.id.clone())));
            menu.item(item.checked(chosen == Some(&account.id)))
        });
    menu.item(open)
}

/// Everyone who can play next to the instance's own game.
pub(super) fn beside_menu(
    menu: PopupMenu,
    id: &InstanceId,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let texts = texts(cx);
    let store = Store::global(cx).read(cx);
    let chosen = store.instances.get(id).and_then(|it| it.account.clone());
    let own_player = store
        .accounts
        .choose(chosen.as_ref())
        .map(|it| it.id.clone());
    let others = store.accounts.accounts.iter();
    let others: Vec<_> = others
        .filter(|it| Some(&it.id) != own_player.as_ref())
        .map(|account| {
            (
                account.clone(),
                store.state_beside(id, &account.id) == PlayState::Ready,
            )
        })
        .collect();
    let id = id.clone();
    menu.submenu(texts.instance.play_beside, window, cx, move |menu, _, _| {
        let menu = menu.label(texts.instance.beside_hint);
        let menu = others.iter().fold(menu, |menu, (account, is_ready)| {
            let (id, player) = (id.clone(), account.id.clone());
            let item = ui::account_item(account, move |store, cx| {
                store.play_beside(&id, &player, false, cx);
            });
            menu.item(item.disabled(!is_ready))
        });
        if others.is_empty() {
            return menu.item(ui::store_item(
                texts.common.add_account,
                Store::go_to_sign_in,
            ));
        }
        menu
    })
}

/// Asks for the name to play with, and remembers it.
fn ask_offline_name(id: InstanceId, name: &str, window: &mut Window, cx: &mut App) {
    let texts = texts(cx);
    ui::ask_text(
        texts.common.offline_name,
        Some(texts.instance.offline_hint.into()),
        name,
        texts.common.play,
        move |name, _, cx| {
            let id = id.clone();
            Store::global(cx).update(cx, |store, cx| {
                store.change_settings(cx, |it| it.launcher.offline_name = Some(name.clone()));
                let options = PlayOptions {
                    offline_name: Some(name),
                    ..PlayOptions::default()
                };
                store.play_with(&id, options, cx);
            });
        },
        window,
        cx,
    );
}

/// Lets the player choose a picture for the instance.
fn choose_icon(id: InstanceId, cx: &mut App) {
    Store::global(cx).update(cx, |_, cx| {
        ui::choose_one(Wanted::File, cx, |store, path, cx| {
            store.run_command(cx, move |forb| async move {
                forb.set_icon(&id, Some(&path)).await
            });
        });
    });
}

/// Lets the player choose another version of the modpack, or says that the instance isn't one.
fn change_pack(id: &InstanceId, window: &mut Window, cx: &mut App) {
    let changed = id.clone();
    ui::with_content(id, window, cx, move |content, window, cx| {
        match content.map(|it| it.modpack) {
            Ok(Some(pack)) => versions::show_for_pack(&changed, &pack, window, cx),
            Ok(None) => ui::show_problem(ForbError::NoModpack, cx),
            Err(error) => ui::show_problem(error, cx),
        }
    });
}

/// The player's folders to choose from.
fn folder_menu<'a>(
    menu: PopupMenu,
    id: &InstanceId,
    groups: impl Iterator<Item = &'a String>,
    current: Option<&str>,
    cx: &App,
) -> PopupMenu {
    let texts = texts(cx);
    let set = |group: Option<String>| {
        let id = id.clone();
        move |store: &mut Store, cx: &mut Context<Store>| {
            let (id, group) = (id.clone(), group.clone());
            store.run_command(cx, move |forb| async move {
                forb.set_group(&id, group.as_deref()).await
            });
        }
    };
    let none = ui::store_item(texts.instance.no_folder, set(None)).checked(current.is_none());
    let menu = groups.fold(menu.item(none), |menu, group| {
        let item = ui::store_item(group.clone(), set(Some(group.clone())));
        menu.item(item.checked(current == Some(group)))
    });
    let id = id.clone();
    menu.separator()
        .item(ui::item(texts.instance.new_folder, move |window, cx| {
            let id = id.clone();
            ui::ask_text(
                texts.instance.new_folder,
                None,
                "",
                texts.common.create,
                move |name, _, cx| {
                    let id = id.clone();
                    ui::run_command(cx, move |forb| async move {
                        forb.set_group(&id, Some(&name)).await
                    });
                },
                window,
                cx,
            );
        }))
}

/// Asks before the modpack goes back to the version from before.
fn ask_to_undo_pack(id: &InstanceId, window: &mut Window, cx: &mut App) {
    let (texts, id) = (texts(cx), id.clone());
    ui::confirm(
        texts.instance.undo_pack_question,
        texts.instance.undo_pack_details,
        texts.instance.go_back,
        ui::Risk::Harmless,
        move |_, cx| {
            let id = id.clone();
            Store::global(cx).update(cx, |store, cx| {
                store.run_file_command(
                    cx,
                    move |forb| async move { forb.undo_pack_update(&id).await },
                );
            });
        },
        window,
        cx,
    );
}

/// Gives new instances the options of this one.
pub(crate) fn use_options(id: &InstanceId, cx: &mut App) {
    let id = id.clone();
    let work = |forb: Forb| async move { forb.use_options_for_new(&id).await };
    ui::run_command_and_say(texts(cx).instance.options_saved, work, cx);
}

/// Asks for the name of a starter kit with the instance's mods.
pub(crate) fn ask_for_kit(id: &InstanceId, window: &mut Window, cx: &mut App) {
    let (texts, id) = (texts(cx), id.clone());
    let store = Store::global(cx).read(cx);
    let name = store.instances.get(&id).map(|it| it.name.clone());
    ui::ask_text(
        texts.instance.save_kit,
        Some(texts.instance.save_kit_hint.into()),
        &name.unwrap_or_default(),
        texts.common.save,
        move |name, window, cx| {
            let (id, chosen) = (id.clone(), name.clone());
            let work = move |forb: Forb, replace| {
                let (id, name) = (id.clone(), chosen.clone());
                async move { forb.save_kit(&id, &name, replace).await }
            };
            ui::save_kit(name, work, window, cx);
        },
        window,
        cx,
    );
}

/// Asks before an instance goes to the Trash.
pub(crate) fn ask_to_delete(id: &InstanceId, window: &mut Window, cx: &mut App) {
    let texts = texts(cx);
    let id = id.clone();
    let name = Store::global(cx)
        .read(cx)
        .instances
        .get(&id)
        .map(|it| it.name.clone());
    ui::confirm(
        (texts.common.delete_question)(&name.unwrap_or_default()),
        texts.instance.delete_details,
        texts.common.move_to_trash,
        ui::Risk::Dangerous,
        move |_, cx| Store::global(cx).update(cx, |store, cx| store.delete(&id, cx)),
        window,
        cx,
    );
}
