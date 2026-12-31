//! Servers in the game's list.

use forb_core::{PlayState, Server, StartIn};
use gpui_kit::{
    component::{Disableable, checkbox::Checkbox, input::Input, tooltip::Tooltip},
    prelude::FluentBuilder,
    *,
};

use super::{ICON_SIZE, PlacesPage};
use crate::{
    full_text::full_text,
    icons,
    pages::instance::panel::Space,
    pictures,
    texts::texts,
    theme::look,
    ui::{self, on_store},
    widgets,
};

impl PlacesPage {
    /// Asks every server that wasn't asked before.
    pub(super) fn ask_new_servers(&mut self, cx: &mut Context<Self>) {
        let addresses = self.servers.iter().map(|it| it.address.clone());
        let new: Vec<_> = addresses
            .filter(|it| !self.statuses.contains_key(it))
            .collect();
        for address in new {
            self.ask(address, cx);
        }
    }

    /// Asks one server how it's doing.
    fn ask(&mut self, address: String, cx: &mut Context<Self>) {
        self.statuses.insert(address.clone(), None);
        let forb = self.store.read(cx).forb.clone();
        let status = {
            let address = address.clone();
            async move { forb.ask_server(&address).await }
        };
        ui::run(cx, status, |this, status, _| {
            let icon = status.as_ref().ok().and_then(|it| it.icon.as_ref());
            if let Some(icon) = icon.and_then(|it| pictures::small_base64(it, ICON_SIZE)) {
                this.icons.insert(address.clone(), icon);
            }
            this.statuses.insert(address, Some(status));
        })
        .detach();
        cx.notify();
    }

    /// One server with its status and menu.
    pub(super) fn server(&self, index: usize, server: &Server, cx: &mut Context<Self>) -> Div {
        let texts = texts(cx);
        let status = self.statuses.get(&server.address);
        let (about, color) = match status {
            None | Some(None) => (texts.common.searching.to_owned(), None),
            Some(Some(Err(_))) => (texts.places.server_offline.to_owned(), Some(look(cx).coral)),
            Some(Some(Ok(status))) => {
                let ping = status.ping.as_millis();
                let players = (texts.places.players_on)(status.players, status.most_players, ping);
                (players, None)
            }
        };
        let status = status.and_then(|it| it.as_ref()?.as_ref().ok());
        // What the server says about itself has no space in a small panel.
        let line = status.map(|it| it.text.split_whitespace().collect::<Vec<_>>().join(" "));
        let line = line.filter(|it| !it.is_empty() && self.space == Space::Large);
        let names = status.map(|it| it.names.join(", "));
        let names = names.filter(|it| !it.is_empty());
        let (id, address) = (self.id.clone(), server.address.clone());
        let is_ready = self.store.read(cx).play_state(&id) == PlayState::Ready;
        let join = widgets::icon_button(
            ("join-server", index),
            icons::play(),
            texts.places.join,
            px(30.),
        )
        .disabled(!is_ready)
        .on_click(on_store(move |store, cx| {
            store.play_in(&id, StartIn::Server(address.clone()), cx);
        }));
        let facts = widgets::facts(line.into_iter().chain([about]), cx);
        widgets::list_row(cx)
            .child(self.icon(&server.address, &server.name, cx))
            .child(
                div()
                    .id(("server-state", index))
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(full_text(server.shown_name())),
                    )
                    .child(facts.when_some(color, |it, color| it.text_color(color)))
                    .when_some(names, |it, names| {
                        it.tooltip(move |window, cx| Tooltip::new(names.clone()).build(window, cx))
                    }),
            )
            .child(self.server_menu(index, server, cx))
            .child(join)
    }

    /// The menu of a server.
    fn server_menu(
        &self,
        index: usize,
        server: &Server,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let (view, server) = (cx.weak_entity(), server.clone());
        let title = server.shown_name();
        ui::more_menu(
            ("server-menu", index),
            Some(&title),
            cx,
            move |menu, _, cx| {
                let texts = texts(cx);
                let address = server.address.clone();
                // Every item needs a copy of what it works with.
                let (asked, edited, reordered, removed) =
                    (view.clone(), view.clone(), view.clone(), view.clone());
                let (address_to_ask, server) = (address.clone(), server.clone());
                let (moved_server, removed_server) = (server.clone(), server.clone());
                menu.item(ui::item(texts.places.ask_again, move |_, cx| {
                    let _ = asked.update(cx, |this, cx| this.ask(address_to_ask.clone(), cx));
                }))
                .item(ui::item(texts.places.copy_address, move |_, cx| {
                    ui::copy_text(address.clone(), cx);
                }))
                .item(ui::item(texts.common.edit, move |window, cx| {
                    edit_server(edited.clone(), Some((index, server.clone())), window, cx);
                }))
                .item(
                    ui::item(texts.places.move_up, move |_, cx| {
                        let _ = reordered.update(cx, |this, cx| {
                            let place = place_of(&this.servers, index, &moved_server);
                            if let Some(place) = place.filter(|it| *it > 0) {
                                let mut servers = this.placed_servers();
                                servers.swap(place, place - 1);
                                this.save_servers(servers, cx);
                            }
                        });
                    })
                    .disabled(index == 0),
                )
                .item(
                    ui::item(texts.common.remove, move |window, cx| {
                        let (removed, name) = (removed.clone(), removed_server.name.clone());
                        let removed_server = removed_server.clone();
                        let work = move |_: &mut Window, cx: &mut App| {
                            let _ = removed.update(cx, |this, cx| {
                                if let Some(place) = place_of(&this.servers, index, &removed_server)
                                {
                                    let mut servers = this.placed_servers();
                                    servers.remove(place);
                                    this.save_servers(servers, cx);
                                }
                            });
                        };
                        ui::ask_to_remove(&name, work, window, cx);
                    })
                    .danger(),
                )
            },
        )
    }

    /// The servers with their places in the list, as `Forb::save_servers` wants them.
    fn placed_servers(&self) -> Vec<(Option<usize>, Server)> {
        let servers = self.servers.iter().cloned().enumerate();
        servers.map(|(place, it)| (Some(place), it)).collect()
    }

    /// Saves the list of servers.
    fn save_servers(&self, servers: Vec<(Option<usize>, Server)>, cx: &mut Context<Self>) {
        let id = self.id.clone();
        self.store.update(cx, |store, cx| {
            store.run_file_command(cx, move |forb| async move {
                forb.save_servers(&id, servers).await
            });
        });
    }
}

/// Where `server` is now, as the list can have changed since it was at `place`.
fn place_of(servers: &[Server], place: usize, server: &Server) -> Option<usize> {
    let is_same = |it: &Server| it.address == server.address && it.name == server.name;
    if servers.get(place).is_some_and(is_same) {
        return Some(place);
    }
    servers.iter().position(is_same)
}

/// Asks for the name and address of a server, a new one without `server`.
pub(super) fn edit_server(
    view: WeakEntity<PlacesPage>,
    server: Option<(usize, Server)>,
    window: &mut Window,
    cx: &mut App,
) {
    let texts = texts(cx);
    let old = server.as_ref().map(|(_, old)| old.clone());
    let takes = old.as_ref().and_then(|it| it.takes_packs) == Some(true);
    let takes = cx.new(|_| takes);
    let (name, address) = old.map(|it| (it.name, it.address)).unwrap_or_default();
    let name = ui::line(name, "", window, cx);
    let address = ui::line(address, "play.example.net", window, cx);
    ui::focus(&name, window, cx);
    let (shown_name, shown_address, shown_takes) = (name.clone(), address.clone(), takes.clone());
    let title = if server.is_some() {
        texts.common.edit
    } else {
        texts.common.add_server
    };
    ui::show_dialog(
        title,
        texts.common.save,
        move |_, cx| {
            let takes = shown_takes.clone();
            div()
                .flex()
                .flex_col()
                .gap(px(14.))
                .child(widgets::field(texts.common.name, Input::new(&shown_name)))
                .child(widgets::field(
                    texts.places.address,
                    Input::new(&shown_address),
                ))
                .child(
                    Checkbox::new("takes-packs")
                        .label(texts.places.takes_packs)
                        .checked(*shown_takes.read(cx))
                        .on_change(move |on: &bool, _, cx| {
                            takes.update(cx, |it, cx| {
                                *it = *on;
                                cx.notify();
                            });
                        }),
                )
                .into_any_element()
        },
        move |_, cx| {
            let Some(address) = ui::typed(&address, cx) else {
                return false;
            };
            let new = Server {
                name: ui::typed(&name, cx).unwrap_or_else(|| address.clone()),
                address,
                takes_packs: takes.read(cx).then_some(true),
                icon: None,
            };
            let _ = view.update(cx, |this, cx| {
                let old = server.as_ref();
                let place = old.and_then(|(place, old)| place_of(&this.servers, *place, old));
                let mut servers = this.placed_servers();
                match place {
                    Some(place) => servers[place].1 = new,
                    None => servers.push((None, new)),
                }
                this.save_servers(servers, cx);
            });
            true
        },
        window,
        cx,
    );
}

#[cfg(test)]
mod test_server {
    use forb_core::Server;

    use super::place_of;

    fn server(name: &str) -> Server {
        Server {
            name: name.into(),
            address: format!("{name}.example.net"),
            takes_packs: None,
            icon: None,
        }
    }

    #[test]
    fn finds_a_server_that_moved() {
        let servers = [server("a"), server("b"), server("a")];
        assert_eq!(place_of(&servers, 2, &server("a")), Some(2));
        assert_eq!(place_of(&servers, 5, &server("b")), Some(1));
        assert_eq!(place_of(&servers, 0, &server("gone")), None);
    }
}
