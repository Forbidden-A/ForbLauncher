//! The page of an instance's server.

use std::{collections::VecDeque, ops::Range};

use forb_core::{Instance, InstanceId, ServerStart, World, own_address};
use gpui_kit::{
    component::{
        ActiveTheme, Disableable,
        button::{Button, ButtonVariants},
        checkbox::Checkbox,
        input::{Input, InputEvent, InputState},
        menu::DropdownMenu,
        slider::{SliderEvent, SliderState},
    },
    prelude::FluentBuilder,
    *,
};

use crate::{
    full_text::full_text,
    settings_form::{DEFAULT_MEMORY, memory_slider},
    store::Store,
    texts::{Texts, texts},
    theme::look,
    ui,
    ui::on_store,
    widgets,
};

/// Where Minecraft's EULA is.
const EULA: &str = "https://aka.ms/MinecraftEULA";
/// How many lines of the log stay, where older ones are forgotten.
const MAX_LINES: usize = 5000;

/// What a server starts with, as chosen on the page.
struct Setup {
    /// Whether it has a world, which then stays.
    has_world: bool,
    memory_mb: Option<u32>,
    default_memory_mb: u32,
    /// The instance's worlds.
    worlds: Vec<World>,
    /// The folder of the chosen one, or `None` for a new world.
    world: Option<String>,
}

/// A server with an instance's version and mods, for playing with friends.
pub(crate) struct ServerPage {
    store: Entity<Store>,
    id: InstanceId,
    /// `None` until it was read.
    setup: Option<Setup>,
    port: Entity<InputState>,
    memory: Entity<SliderState>,
    /// Whether the player agreed to Minecraft's EULA, or `None` until it's known.
    agreed: Option<bool>,
    lines: VecDeque<SharedString>,
    /// The number of the first line that isn't in `lines`.
    next: u64,
    /// Whether the server ran when the page was updated last.
    was_running: bool,
    command: Entity<InputState>,
    scroll: UniformListScrollHandle,
    /// Where others in the same network find the server.
    address: Option<String>,
    _subscriptions: [Subscription; 4],
}

impl ServerPage {
    /// Creates the page and reads what the server needs.
    pub(crate) fn new(
        store: &Entity<Store>,
        id: InstanceId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let command = cx.new(|cx| InputState::new(window, cx).placeholder("op Steve"));
        let default_port = ServerStart::DEFAULT_PORT.to_string();
        let port = ui::line(default_port.clone(), default_port, window, cx);
        let memory = memory_slider(DEFAULT_MEMORY, cx);
        let subscriptions = [
            cx.observe(&port, |_, _, cx| cx.notify()),
            cx.subscribe(&memory, |this, _, event, cx| {
                if let (SliderEvent::Change(value), Some(setup)) = (event, &mut this.setup) {
                    setup.memory_mb = Some(value.end() as u32);
                    cx.notify();
                }
            }),
            cx.observe(store, |this, _, cx| this.read(cx)),
            cx.subscribe_in(&command, window, |this, command, event, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    let text = ui::typed(command, cx);
                    command.update(cx, |it, cx| it.set_value("", window, cx));
                    if let Some(text) = text {
                        this.store.read(cx).forb.tell_server(&this.id, &text);
                    }
                }
            }),
        ];

        let forb = store.read(cx).forb.clone();
        let agreed = {
            let id = id.clone();
            cx.background_spawn(async move { forb.has_agreed_to_eula(&id).await })
        };
        cx.spawn(async move |this, cx| {
            let agreed = agreed.await.unwrap_or(false);
            let _ = this.update(cx, |this: &mut Self, cx| {
                this.agreed = Some(agreed);
                cx.notify();
            });
        })
        .detach();
        let mut page = Self {
            store: store.clone(),
            id,
            setup: None,
            port,
            memory,
            agreed: None,
            lines: VecDeque::new(),
            next: 0,
            was_running: false,
            command,
            scroll: UniformListScrollHandle::new(),
            address: own_address(),
            _subscriptions: subscriptions,
        };
        page.read(cx);
        page.read_setup(window, cx);
        page
    }

    /// Fills the fields with what the server started with the last time.
    fn read_setup(&self, window: &mut Window, cx: &mut Context<Self>) {
        let (forb, id) = (self.store.read(cx).forb.clone(), self.id.clone());
        let read = cx.background_spawn(async move {
            let setup = forb.server_setup(&id).await?;
            let worlds = if setup.has_world {
                Vec::new()
            } else {
                forb.instance_content(&id).await?.worlds
            };
            Ok((setup, worlds))
        });
        cx.spawn_in(window, async move |this, cx| {
            let read = read.await;
            let _ = this.update_in(cx, |this, window, cx| match read {
                Ok((setup, worlds)) => {
                    this.port.update(cx, |it, cx| {
                        it.set_value(setup.port.to_string(), window, cx);
                    });
                    let memory = setup.memory_mb.unwrap_or(setup.default_memory_mb);
                    this.memory.update(cx, |it, cx| {
                        it.set_value(memory as f32, window, cx);
                    });
                    this.setup = Some(Setup {
                        has_world: setup.has_world,
                        memory_mb: setup.memory_mb,
                        default_memory_mb: setup.default_memory_mb,
                        worlds,
                        world: None,
                    });
                    cx.notify();
                }
                Err(error) => ui::show_problem(error, cx),
            });
        })
        .detach();
    }

    /// Looks whether the server made a world, after it stopped.
    fn read_world(&self, cx: &mut Context<Self>) {
        let (forb, id) = (self.store.read(cx).forb.clone(), self.id.clone());
        let read = async move { forb.server_setup(&id).await };
        ui::run(cx, read, |this, read, _| {
            if let (Ok(read), Some(setup)) = (read, &mut this.setup) {
                setup.has_world = read.has_world;
            }
        })
        .detach();
    }

    /// The port that the player typed, if it's one.
    fn typed_port(&self, cx: &App) -> Option<u16> {
        let port = ui::text_of(&self.port, cx).parse().ok();
        port.filter(|it| *it != 0)
    }

    /// Where others find the server, with the port if it isn't the default one.
    fn at(&self, address: &str, cx: &App) -> String {
        match self.typed_port(cx) {
            Some(port) if port != ServerStart::DEFAULT_PORT => format!("{address}:{port}"),
            _ => address.to_owned(),
        }
    }

    /// Adds what the server printed since the last time, starting again with a new server.
    fn read(&mut self, cx: &mut Context<Self>) {
        let store = self.store.read(cx);
        let is_running = store.runs_server(&self.id);
        if is_running && !self.was_running {
            self.lines.clear();
            self.next = 0;
        }
        let has_stopped = self.was_running && !is_running;
        self.was_running = is_running;
        let (new, next) = store.forb.server_log(&self.id, self.next);
        self.next = next;
        if self.scroll.is_scrolled_to_end().unwrap_or(true) {
            self.scroll.scroll_to_bottom();
        }
        self.lines
            .extend(new.iter().map(|it| widgets::log_text(it)));
        while self.lines.len() > MAX_LINES {
            self.lines.pop_front();
        }
        if has_stopped {
            self.read_world(cx);
        }
        cx.notify();
    }

    /// Saves whether the player agrees to Minecraft's EULA.
    fn agree(&mut self, agrees: bool, cx: &mut Context<Self>) {
        let (forb, id) = (self.store.read(cx).forb.clone(), self.id.clone());
        ui::run(
            cx,
            async move { forb.agree_to_eula(&id, agrees).await },
            move |this, saved, cx| {
                this.agreed = Some(agrees == saved.is_ok());
                if let Err(error) = saved {
                    ui::show_problem(error, cx);
                }
            },
        )
        .detach();
    }

    /// The checkbox for the EULA, once it's known whether the player agreed.
    fn eula(&self, cx: &mut Context<Self>) -> Option<Div> {
        let agreed = self.agreed?;
        let texts = texts(cx);
        let agree = Checkbox::new("eula")
            .checked(agreed)
            .label(texts.server.eula_agree)
            .on_change(cx.listener(|this, on: &bool, _, cx| {
                this.agree(*on, cx);
            }));
        let read = Button::new("read-eula")
            .link()
            .label(texts.server.eula_read)
            .on_click(|_, _, cx| cx.open_url(EULA));
        Some(widgets::row(cx).gap(px(14.)).child(agree).child(read))
    }

    /// The port, the memory and the world, or `None` until they were read.
    fn settings(&self, cx: &mut Context<Self>) -> Option<Div> {
        let texts = texts(cx);
        let setup = self.setup.as_ref()?;
        let is_wrong = self.typed_port(cx).is_none();
        let port = widgets::checked_setting(
            texts.server.server_port,
            texts.server.server_port_hint,
            is_wrong.then(|| texts.server.server_port_wrong.to_owned()),
            div()
                .w(px(110.))
                .child(Input::new(&self.port).h(widgets::CONTROL_HEIGHT)),
            cx,
        );

        let shown = setup.memory_mb.unwrap_or(setup.default_memory_mb);
        let choose = ui::on_choice(cx, |this: &mut Self, own: bool, _, cx| {
            let chosen = this.memory.read(cx).value().end() as u32;
            if let Some(setup) = &mut this.setup {
                setup.memory_mb = own.then_some(chosen);
            }
        });
        let is_own = setup.memory_mb.is_some();
        let kinds = widgets::automatic_or_own("server-memory", is_own, choose, cx);
        let memory = widgets::setting(texts.common.memory, Some(texts.gigabytes(shown)), kinds, cx);
        let slider = is_own.then(|| widgets::memory_slider(&self.memory, cx));
        let world = (!setup.has_world).then(|| self.world(setup, cx));
        let settings = div()
            .border_b_1()
            .border_color(look(cx).hairline)
            .child(port.border_t_0())
            .child(memory)
            .children(slider)
            .children(world);
        Some(widgets::narrow(widgets::FORM_WIDTH, settings, cx))
    }

    /// Which world the server starts with.
    fn world(&self, setup: &Setup, cx: &mut Context<Self>) -> Div {
        let texts = texts(cx);
        let chosen = setup
            .worlds
            .iter()
            .find(|it| setup.world.as_ref() == Some(&it.folder));
        let name = chosen.map_or(texts.server.new_world.into(), |world| {
            SharedString::from(&world.name)
        });
        let worlds: Vec<_> = [(None, texts.server.new_world.into())]
            .into_iter()
            .chain(
                setup
                    .worlds
                    .iter()
                    .map(|it| (Some(it.folder.clone()), SharedString::from(&it.name))),
            )
            .collect();
        let has_worlds = !setup.worlds.is_empty();
        let (page, current) = (cx.weak_entity(), setup.world.clone());
        let choose = widgets::dropdown("server-world", name, px(220.), cx)
            .disabled(!has_worlds)
            .dropdown_menu(move |menu, _, _| {
                worlds.iter().fold(menu, |menu, (folder, name)| {
                    let (page, chosen) = (page.clone(), folder.clone());
                    let item = ui::item(name.clone(), move |_, cx| {
                        let _ = page.update(cx, |this: &mut Self, cx| {
                            if let Some(setup) = &mut this.setup {
                                setup.world.clone_from(&chosen);
                            }
                            cx.notify();
                        });
                    });
                    menu.item(item.checked(*folder == current))
                })
            });
        let hint = has_worlds.then(|| texts.server.server_world_hint.to_owned());
        widgets::setting(texts.common.one_world, hint, choose, cx)
    }

    /// The visible lines of the log.
    fn rows(&self, range: Range<usize>) -> Vec<Stateful<Div>> {
        let lines = range.filter_map(|row| Some((row, self.lines.get(row)?)));
        lines
            .map(|(row, line)| {
                div()
                    // Many lines have the same text.
                    .id(("server-line", row))
                    .h(widgets::LOG_LINE_HEIGHT)
                    .whitespace_nowrap()
                    .child(full_text(line.clone()))
            })
            .collect()
    }

    /// The box with the server's log.
    fn log(&self, cx: &mut Context<Self>) -> Div {
        let rows = cx.processor(|this, range, _, _| this.rows(range));
        let longest = (0..self.lines.len()).max_by_key(|it| self.lines[*it].len());
        let lines = uniform_list("server-log", self.lines.len(), rows)
            .size_full()
            .with_width_from_item(longest)
            .with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::Unconstrained)
            .track_scroll(&self.scroll);
        widgets::log_box(cx).child(lines)
    }

    /// The button that starts or stops the server.
    fn start_button(&self, store: &Store, texts: &Texts, cx: &App) -> AnyElement {
        let id = self.id.clone();
        if !store.runs_server(&id) {
            let start = self.setup.as_ref().zip(self.typed_port(cx));
            let start = start.map(|(setup, port)| ServerStart {
                port,
                memory_mb: setup.memory_mb,
                world: setup.world.clone(),
            });
            let can_start = self.agreed == Some(true) && start.is_some() && can_host(store, &id);
            let button = Button::new("start-server")
                .label(texts.server.start_server)
                .when_some(start, |it, start| {
                    it.on_click(on_store(move |store, cx| {
                        store.run_server(&id, start.clone(), cx);
                    }))
                });
            return widgets::main_button_if(can_start, button, cx).into_any_element();
        }
        let is_stopping = store
            .forb
            .running_server(&self.id)
            .is_some_and(|it| it.stopping);
        let name = if is_stopping {
            texts.common.stopping
        } else {
            texts.common.stop
        };
        let stop = Button::new("stop-server")
            .label(name)
            .loading(is_stopping)
            .on_click(on_store(move |store, cx| store.stop_server(&id, cx)));
        widgets::header_button(stop, cx).into_any_element()
    }

    /// Ends a server that doesn't stop, after a question.
    fn end_button(&self, store: &Store, texts: &'static Texts) -> Option<Button> {
        let server = store.forb.running_server(&self.id)?;
        let id = self.id.clone();
        let end = move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
            let id = id.clone();
            ui::confirm(
                texts.server.end_server,
                texts.server.end_server_hint,
                texts.server.end_server,
                ui::Risk::Dangerous,
                move |_, cx| Store::global(cx).read(cx).forb.end_server(&id),
                window,
                cx,
            );
        };
        let button = Button::new("end-server")
            .ghost()
            .label(texts.server.end_server);
        (server.started && server.stopping).then(|| button.on_click(end))
    }

    /// The button that opens the server's folder.
    fn folder_button(&self, texts: &Texts) -> Button {
        let id = self.id.clone();
        Button::new("server-files")
            .ghost()
            .label(texts.common.open_folder)
            .on_click(on_store(move |store, cx| {
                let id = id.clone();
                store.run_command_then(
                    cx,
                    move |forb| async move { forb.server_files(&id).await },
                    |_, folder, cx| cx.open_with_system(&folder),
                );
            }))
    }
}

/// Whether Forb can start a server with the mod loader of the instance `id`.
fn can_host(store: &Store, id: &InstanceId) -> bool {
    let loader = store.instances.get(id).and_then(Instance::loader_kind);
    loader.is_none_or(forb_core::can_host)
}

impl Render for ServerPage {
    /// Draws the settings, and the log once the server runs.
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let texts = texts(cx);
        let store = self.store.read(cx);
        let Some(instance) = store.instances.get(&self.id) else {
            return div().into_any_element();
        };
        let version = texts.version_line(&instance.version_id, instance.loader.as_ref());
        let name = instance.name.clone();
        let tile = widgets::instance_tile(instance, px(48.), cx);
        let has_started = store
            .forb
            .running_server(&self.id)
            .is_some_and(|it| it.started);
        let button = self.start_button(store, texts, cx);
        let folder = self.folder_button(texts);
        let end = self.end_button(store, texts);
        let unsupported = (!can_host(store, &self.id)).then(|| {
            let text = widgets::paragraph(texts.server.no_quilt_servers, cx);
            text.text_color(cx.theme().danger)
        });
        let is_running = store.runs_server(&self.id);
        let where_to = has_started.then(|| {
            let address = self.address.clone().unwrap_or_default();
            let (own, address) = (self.at("localhost", cx), self.at(&address, cx));
            widgets::quiet((texts.server.server_where)(&own, &address), cx)
        });
        let hint = (!is_running).then(|| widgets::quiet(texts.server.server_hint, cx));
        let friends = self
            .address
            .as_ref()
            .filter(|_| !is_running)
            .map(|address| {
                let port = self.typed_port(cx).unwrap_or(ServerStart::DEFAULT_PORT);
                widgets::quiet(
                    (texts.server.server_friends)(&self.at(address, cx), port),
                    cx,
                )
            });
        let log = (!self.lines.is_empty()).then(|| self.log(cx));
        let command = has_started.then(|| {
            div()
                .flex_none()
                .text_left()
                .font_family(cx.theme().mono_font_family.clone())
                .child(Input::new(&self.command))
        });

        let settings = (!is_running).then(|| self.settings(cx)).flatten();
        let about = widgets::row(cx)
            .flex_none()
            .gap(px(12.))
            .child(tile)
            .child(widgets::two_lines(name.clone(), version, cx));
        let header = widgets::header((texts.common.server_of)(&name), cx)
            .child(widgets::header_button(folder, cx))
            .children(end.map(|it| widgets::header_button(it, cx)))
            .child(button);
        let body = widgets::card(cx)
            .flex_1()
            .min_h_0()
            .px(widgets::PAGE_MARGIN)
            .py(px(20.))
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(about)
            .children(hint)
            .children(unsupported)
            // Nothing starts before it's ticked.
            .children(self.eula(cx))
            .children(settings)
            .children(friends)
            .children(where_to)
            .children(log)
            .children(command);
        widgets::fixed_page(header).child(body).into_any_element()
    }
}
