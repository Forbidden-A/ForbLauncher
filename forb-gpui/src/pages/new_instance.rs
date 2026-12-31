//! The page that makes a new instance, from nothing, a modpack, a file or another launcher.

use std::{collections::HashMap, iter, sync::Arc};

use forb_core::{
    Daylight, Flower, Frame, IncludedVersions, Instance, Kit, Loader, LoaderKind, LoaderVersion,
    WindowShape, one_flower,
};
use gpui_kit::{
    assets,
    base::{IndexPath, LogicalStyledExt},
    component::{
        Disableable, Icon, IconName, Selectable, Sizable,
        button::Button,
        input::{Input, InputEvent, InputState},
        progress::Progress,
        select::{Select, SelectEvent, SelectState},
        slider::{Slider, SliderEvent, SliderState},
        tooltip::Tooltip,
    },
    prelude::FluentBuilder,
    *,
};

use super::import::import;
use crate::{
    browser::Browser,
    full_text::full_text,
    names::Names,
    pictures,
    settings_form::{DEFAULT_MEMORY, memory_slider},
    store::{Creating, NewDetails, NewFrom, Page, Store},
    texts::texts,
    theme::{RADIUS, at_least, look, text_size},
    ui::{self, on_store},
    widgets::{self, CONTROL_HEIGHT, FrameLook},
};

/// How wide the card with the window is.
const PREVIEW: f32 = 506.;
/// The flower box is a little wider than the window.
const FLOWERS: (f32, f32) = (488., 72.);
/// In a window that's narrower, the preview is below the form.
const LEAST_WIDE: Pixels = px(1180.);
/// The small card is next to the form if there's this much space besides the four buttons for
/// where the instance comes from.
const CARD_SPACE: Pixels = px(350.);
/// How big the small card is, like one on Home.
const CARD: Size<Pixels> = size(px(228.), px(306.));
/// How wide the buttons for where it comes from are, in every case.
const START: Pixels = px(138.);

/// What a picture of the window depends on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct Drawn {
    frame: Frame,
    is_dark: bool,
    is_big: bool,
}

type Versions = Names;

/// A form that makes an instance.
pub(crate) struct NewInstancePage {
    store: Entity<Store>,
    name: Entity<InputState>,
    versions: Entity<SelectState<Versions>>,
    version: Option<SharedString>,
    loader: Option<LoaderKind>,
    loader_versions: Entity<SelectState<Versions>>,
    loader_version: Option<SharedString>,
    /// What `loader_versions` lists.
    listed_loader: Option<(LoaderKind, String)>,
    /// The player's starter kits, and the name of the chosen one.
    kits: Vec<Kit>,
    kit: Option<String>,
    included: IncludedVersions,
    /// The modpacks to browse, once the player wanted to see them.
    browser: Option<Entity<Browser>>,
    link: Entity<InputState>,
    frame: Frame,
    flower: Flower,
    /// The chosen memory, or `None` for an automatic one.
    memory_mb: Option<u32>,
    memory: Entity<SliderState>,
    /// Whether the window is big, with what changes it, instead of on a small card.
    shows_look: bool,
    /// By how they look.
    pictures: HashMap<Drawn, Arc<RenderImage>>,
    /// What's being drawn, or was drawn last.
    drawing: Option<(Drawn, Task<()>)>,
    /// Whether `versions` has the store's list.
    listed: bool,
    _subscriptions: [Subscription; 7],
}

impl NewInstancePage {
    /// Creates the page with a random frame and flower.
    pub(crate) fn new(store: &Entity<Store>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let name = cx.new(|cx| InputState::new(window, cx));
        ui::focus(&name, window, cx);
        let versions = cx
            .new(|cx| SelectState::new(Names::new(Vec::new()), None, window, cx).searchable(true));
        let loader_versions = cx
            .new(|cx| SelectState::new(Names::new(Vec::new()), None, window, cx).searchable(true));

        let link = ui::line("", "https://modrinth.com/modpack/…", window, cx);
        let everywhere = store.read(cx).settings.game.memory_mb;
        let memory = memory_slider(everywhere.unwrap_or(DEFAULT_MEMORY), cx);
        let subscriptions = [
            cx.subscribe(&memory, |this, _, event, cx| {
                if let SliderEvent::Change(value) = event {
                    this.memory_mb = Some(value.end() as u32);
                    cx.notify();
                }
            }),
            cx.observe_in(store, window, |this, _, window, cx| {
                if !this.listed {
                    this.list_versions(window, cx);
                }
                this.list_loader_versions(window, cx);
                cx.notify();
            }),
            cx.subscribe(&loader_versions, |this, _, event, cx| {
                let SelectEvent::Confirm(version) = event;
                this.loader_version.clone_from(version);
                cx.notify();
            }),
            cx.subscribe_in(&versions, window, |this, _, event, window, cx| {
                let SelectEvent::Confirm(version) = event;
                this.version.clone_from(version);
                this.suggest_name(window, cx);
                this.load_loader_versions(window, cx);
                cx.notify();
            }),
            cx.subscribe(&name, |this, _, event, cx| match event {
                InputEvent::PressEnter { .. } => this.create(cx),
                InputEvent::Change => cx.notify(),
                _ => {}
            }),
            cx.observe(&link, |_, _, cx| cx.notify()),
            cx.on_release(|this, cx| {
                for (_, picture) in this.pictures.drain() {
                    cx.drop_image(picture, None);
                }
            }),
        ];
        let mut page = Self {
            store: store.clone(),
            name,
            versions,
            version: None,
            loader: None,
            loader_versions,
            loader_version: None,
            listed_loader: None,
            kits: Vec::new(),
            kit: None,
            included: IncludedVersions::default(),
            browser: None,
            link,
            frame: Frame::random(),
            flower: Flower::random(),
            memory_mb: None,
            memory,
            shows_look: false,
            pictures: HashMap::new(),
            drawing: None,
            listed: false,
            _subscriptions: subscriptions,
        };
        if store.read(cx).making.versions.is_none() {
            store.update(cx, |store, cx| store.load_versions(cx));
        }
        page.list_versions(window, cx);
        page.read_kits(cx);
        page
    }

    /// Goes to the field that searches for modpacks, if they're shown.
    pub(crate) fn find(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.store.read(cx).navigation.new_from == NewFrom::Modpacks
            && let Some(browser) = &self.browser
        {
            browser.update(cx, |it, cx| it.find(window, cx));
        }
    }

    /// Reads the starter kits to choose from.
    fn read_kits(&self, cx: &mut Context<Self>) {
        let forb = self.store.read(cx).forb.clone();
        ui::run(cx, async move { forb.kits().await }, |this, kits, _| {
            // Without them, the page just doesn't offer any.
            this.kits = kits.unwrap_or_default();
        })
        .detach();
    }

    /// Fills the list, and keeps the chosen version if it's still in there.
    fn list_versions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(versions) = &self.store.read(cx).making.versions else {
            return;
        };

        let ids = versions.to_choose(self.included, None).into_iter();
        let ids: Vec<_> = ids.map(|it| SharedString::from(&it.id)).collect();
        let wanted = self
            .version
            .clone()
            .unwrap_or_else(|| (&versions.latest_release).into());
        let index = ids.iter().position(|id| *id == wanted).unwrap_or(0);
        self.version = ids.get(index).cloned();
        self.listed = true;
        self.versions.update(cx, |state, cx| {
            state.set_items(Names::new(ids), window, cx);
            state.set_selected_index(Some(IndexPath::new(index)), window, cx);
        });
        self.suggest_name(window, cx);
        self.load_loader_versions(window, cx);
    }

    /// The loader and version of Minecraft that were chosen.
    fn loader_key(&self) -> Option<(LoaderKind, String)> {
        let version = self.version.as_ref()?;
        Some((self.loader?, version.to_string()))
    }

    /// Loads the versions of the chosen mod loader.
    fn load_loader_versions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.loader_version = None;
        self.listed_loader = None;
        if let Some((kind, version)) = self.loader_key() {
            self.store.update(cx, |store, cx| {
                store.load_loader_versions(kind, &version, cx);
            });
            self.list_loader_versions(window, cx);
        }
    }

    /// Fills the loader's list once its versions are there, and picks the newest stable one.
    fn list_loader_versions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let key = self.loader_key();
        if key.is_none() || self.listed_loader == key {
            return;
        }
        let loaded = &self.store.read(cx).making.loader_versions;
        let Some(Some(versions)) = key.as_ref().and_then(|key| loaded.get(key)) else {
            return;
        };

        let index = LoaderVersion::best(versions);
        let ids: Vec<_> = versions
            .iter()
            .map(|it| SharedString::from(&it.version))
            .collect();
        self.loader_version = index.and_then(|it| ids.get(it).cloned());
        self.listed_loader = key;
        self.loader_versions.update(cx, |state, cx| {
            state.set_items(Names::new(ids), window, cx);
            state.set_selected_index(index.map(IndexPath::new), window, cx);
        });
    }

    /// Shows the name that an empty name stands for.
    fn suggest_name(&self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.version.as_deref().map(Instance::default_name);
        self.name.update(cx, |state, cx| {
            state.set_placeholder(name.unwrap_or_default(), window, cx);
        });
    }

    /// Makes the instance with what the player chose.
    fn create(&mut self, cx: &mut Context<Self>) {
        let Some(version) = self.version.clone() else {
            return;
        };
        if self.store.read(cx).making.creating.is_some() {
            return;
        }

        let loader = match (self.loader, &self.loader_version) {
            (Some(kind), Some(version)) => Some(Loader {
                kind,
                version: version.to_string(),
            }),
            // Its versions aren't there yet, or it doesn't support this one.
            (Some(_), None) => return,
            (None, _) => None,
        };

        // Mods need a loader.
        let kit = self
            .kits
            .iter()
            .find(|it| loader.is_some() && self.kit.as_ref() == Some(&it.name))
            .cloned();
        let typed_name = self.name.read(cx).value();
        let name = match typed_name.trim() {
            "" => Instance::default_name(&version),
            typed_name => typed_name.to_owned(),
        };
        self.store.update(cx, |store, cx| {
            let details = NewDetails {
                frame: self.frame,
                flower: self.flower,
                memory_mb: self.memory_mb,
            };
            store.create(name, version.to_string(), loader, kit, details, cx);
        });
    }

    /// Where the instance comes from.
    fn starts(&self, cx: &mut Context<Self>) -> Div {
        let texts = texts(cx);
        let look = look(cx);
        let tile = |id, icon, name: &'static str, is_chosen: bool| {
            Button::new(id)
                .flex_none()
                .w(at_least(START))
                .h(px(78.))
                .p_0()
                .border_2()
                .border_color(if is_chosen {
                    look.accent
                } else {
                    transparent_black()
                })
                .bg(if is_chosen { look.selected } else { look.card })
                .selected(is_chosen)
                .accessibility_label(name)
                .child(
                    div()
                        .size_full()
                        .px(px(13.))
                        .flex()
                        .flex_col()
                        .justify_center()
                        .gap(px(7.))
                        .text_start(cx)
                        .child(widgets::row(cx).child(Icon::new(icon).with_size(px(19.))))
                        .child(
                            div()
                                .truncate()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(full_text(name)),
                        ),
                )
        };
        let chosen = self.store.read(cx).navigation.new_from;
        let starts = [
            (
                NewFrom::Nothing,
                assets::IconName::Sprout,
                texts.new_instance.blank,
            ),
            (
                NewFrom::Modpacks,
                assets::IconName::Package,
                texts.common.modpacks,
            ),
            (
                NewFrom::File,
                assets::IconName::FileArchive,
                texts.new_instance.modpack_file,
            ),
            (
                NewFrom::Launchers,
                assets::IconName::Import,
                texts.common.import,
            ),
        ];
        let starts = starts.map(|(from, icon, name)| {
            tile(("start", from as usize), icon, name, from == chosen).on_click(cx.listener(
                move |this, _, window, cx| {
                    this.store
                        .update(cx, |store, cx| store.make_instance(from, cx));
                    this.find(window, cx);
                },
            ))
        });
        widgets::row(cx).flex_wrap().gap(px(10.)).children(starts)
    }

    /// Choosing a modpack that's somewhere else.
    fn file_form(&self, cx: &App) -> Div {
        let texts = texts(cx);
        let button = Button::new("choose-file")
            .h(CONTROL_HEIGHT)
            .icon(assets::IconName::FileArchive)
            .label(texts.new_instance.choose_file)
            .on_click(on_store(Store::choose_file_to_import));
        let choose = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(widgets::row(cx).child(button))
            .child(widgets::hint(texts.new_instance.modpack_file_hint, cx));
        let has_link = ui::typed(&self.link, cx).is_some();
        let link = self.link.clone();
        let install = Button::new("install-link")
            .icon(IconName::Plus)
            .label(texts.common.install)
            .h(CONTROL_HEIGHT)
            .disabled(!has_link)
            .on_click(move |_, _, cx: &mut App| {
                if let Some(link) = ui::typed(&link, cx) {
                    Store::global(cx).update(cx, |store, cx| store.install_from_link(link, cx));
                }
            });
        // Beside the link, because a file is installed as soon as it's chosen.
        let link = widgets::row(cx)
            .gap(px(10.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(Input::new(&self.link).h(CONTROL_HEIGHT)),
            )
            .child(install);
        let buttons = widgets::row(cx).pt(px(18.)).justify_end().child(cancel(cx));
        div()
            .child(line(texts.new_instance.modpack_file, choose, cx))
            .child(line(texts.new_instance.or_a_link, link, cx))
            .child(buttons.border_t_1().border_color(look(cx).hairline))
    }

    /// The fields for an instance from nothing.
    fn form(&self, cx: &mut Context<Self>) -> Div {
        let texts = texts(cx);
        let include = ui::on_choice(cx, |this: &mut Self, included, window, cx| {
            this.included = included;
            this.list_versions(window, cx);
        });
        let version = widgets::row(cx)
            .flex_wrap()
            .gap(px(18.))
            .child(
                div().w(at_least(px(160.))).child(
                    Select::new(&self.versions)
                        .h(CONTROL_HEIGHT)
                        .placeholder(texts.common.loading)
                        .search_placeholder(texts.common.search),
                ),
            )
            .child(widgets::included_versions(self.included, include, cx));
        let loader = widgets::row(cx)
            .flex_wrap()
            .gap(px(12.))
            .child(self.loaders(cx))
            .children(self.loader.map(|kind| self.loader_version(kind, cx)));
        let has_kits = self.loader.is_some() && !self.kits.is_empty();
        let is_waiting = self.loader.is_some() && self.loader_version.is_none();
        // Why it can't be created yet.
        let reason = if is_waiting {
            texts.new_instance.loader_versions_missing
        } else {
            texts.new_instance.new_instance_hint
        };
        let create = Button::new("create")
            .icon(IconName::Plus)
            .label(texts.common.create)
            .on_click(cx.listener(|this, _, _, cx| this.create(cx)));
        let end = widgets::row(cx)
            .pt(px(18.))
            .gap(px(10.))
            .border_t_1()
            .border_color(look(cx).hairline)
            .child(widgets::hint(reason, cx).flex_1().min_w_0())
            .child(cancel(cx))
            .child(widgets::main_button_if(!is_waiting, create, cx));
        div()
            .child(line(
                texts.common.name,
                Input::new(&self.name).h(CONTROL_HEIGHT),
                cx,
            ))
            .child(line(texts.new_instance.minecraft, version, cx))
            .child(line(texts.common.mod_loader, loader, cx))
            .children(has_kits.then(|| self.kits(cx)))
            .child(self.memory(cx))
            .child(end)
    }

    /// The memory of the new instance, automatic or chosen.
    fn memory(&self, cx: &mut Context<Self>) -> Div {
        let texts = texts(cx);
        let choose = ui::on_choice(cx, |this: &mut Self, own: bool, _, cx| {
            let shown = this.memory.read(cx).value().end() as u32;
            this.memory_mb = own.then_some(shown);
        });
        let is_own = self.memory_mb.is_some();
        let everywhere = self.store.read(cx).settings.game.memory_mb;
        let hint = match (self.memory_mb, everywhere) {
            (Some(megabytes), _) => texts.gigabytes(megabytes),
            (None, Some(megabytes)) => (texts.common.as_everywhere)(&texts.gigabytes(megabytes)),
            (None, None) => texts.common.memory_automatic.into(),
        };
        let slider =
            is_own.then(|| Slider::new(&self.memory).accessibility_label(texts.common.memory));
        let memory = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                widgets::row(cx)
                    .flex_wrap()
                    .gap(px(12.))
                    .child(widgets::automatic_or_own("new-memory", is_own, choose, cx))
                    .child(widgets::hint(hint, cx)),
            )
            .children(slider);
        line(texts.common.memory, memory, cx)
    }

    /// The mod loaders to choose from.
    fn loaders(&self, cx: &mut Context<Self>) -> Div {
        let choose = ui::on_choice(cx, |this: &mut Self, kind, window, cx| {
            this.loader = kind;
            this.load_loader_versions(window, cx);
        });
        widgets::loaders("loader", self.loader, choose, cx)
    }

    /// The starter kits to choose from.
    fn kits(&self, cx: &mut Context<Self>) -> Div {
        let texts = texts(cx);
        let names = self.kits.iter().map(|it| it.name.clone());
        let kits = names.map(|it| (Some(it.clone()), it.into()));
        let choices = iter::once((None, texts.new_instance.no_kit.into())).chain(kits);
        let choose = ui::on_choice(cx, |this: &mut Self, kit, _, _| {
            this.kit = kit;
        });
        let choices = widgets::choices("kit", choices, self.kit.clone(), choose, cx);
        let kits = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(choices)
            .child(widgets::hint(texts.new_instance.no_kits, cx));
        line(texts.new_instance.starter_kit, kits, cx)
    }

    /// The versions of the mod loader, or that there are none.
    fn loader_version(&self, kind: LoaderKind, cx: &mut Context<Self>) -> Div {
        let texts = texts(cx);
        let version = self.version.as_deref().unwrap_or_default();
        let key = (kind, version.to_owned());
        let known = self.store.read(cx).making.loader_versions.get(&key);
        if let Some(Some(versions)) = known
            && versions.is_empty()
        {
            let text = (texts.common.loader_unavailable)(&kind.to_string(), version);
            return div()
                .text_color(look(cx).coral)
                .child(widgets::paragraph(text, cx));
        }

        // The store only forgets them if they couldn't be loaded.
        if known.is_none() && self.version.is_some() {
            let again = Button::new("load-again")
                .label(texts.common.try_again)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.load_loader_versions(window, cx);
                    cx.notify();
                }));
            return div().child(again);
        }

        div().w(at_least(px(160.))).child(
            Select::new(&self.loader_versions)
                .h(CONTROL_HEIGHT)
                .placeholder(texts.common.loading)
                .disabled(self.listed_loader.as_ref() != Some(&key))
                .search_placeholder(texts.common.search),
        )
    }

    /// What the picture of the window depends on now.
    fn drawn(&self, cx: &App) -> Drawn {
        Drawn {
            frame: self.frame,
            is_dark: look(cx).dark,
            is_big: self.shows_look,
        }
    }

    /// The name that the instance gets.
    fn shown_name(&self, cx: &App) -> String {
        if let Some(creating) = &self.store.read(cx).making.creating {
            return creating.name.clone();
        }
        ui::typed(&self.name, cx)
            .or_else(|| self.version.as_deref().map(Instance::default_name))
            .unwrap_or_default()
    }

    /// The instance like on Home, where a click opens what changes its look.
    fn small_card(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let frame = FrameLook::quiet(self.frame, cx);
        let picture = self.pictures.get(&self.drawn(cx)).map(|picture| {
            img(picture.clone())
                .absolute()
                .top(px(10.))
                .left(px(10.))
                .w(px(208.))
                .h(px(204.))
        });
        let flowers = widgets::flowers_of(self.flower, None, 0, (212., 72.), cx)
            .absolute()
            .top(px(152.))
            .left(px(8.));
        let version_id = self.version.as_deref().unwrap_or_default();
        let version = match self.loader {
            Some(loader) => format!("{loader} · {version_id}"),
            None => version_id.to_owned(),
        };
        let text = div()
            .flex_1()
            .min_w_0()
            .child(widgets::heading(17., self.shown_name(cx)).truncate())
            .child(
                div()
                    .truncate()
                    .text_size(text_size(12.))
                    .text_color(frame.quiet)
                    .child(full_text(version)),
            );
        let icon = Icon::new(assets::IconName::Palette).with_size(px(18.));
        let bottom = widgets::row(cx)
            .absolute()
            .left_0()
            .top(px(222.))
            .w_full()
            .h(at_least(px(74.)))
            .px(px(18.))
            .gap(px(8.))
            .child(text)
            .child(icon.text_color(frame.text));
        let name = texts(cx).common.window_look;
        div()
            .id("show-look")
            .flex_none()
            .w(CARD.width)
            .h(CARD.height + at_least(px(74.)) - px(74.))
            .cursor_pointer()
            .tab_index(0)
            .role(Role::Button)
            .aria_label(name)
            .tooltip(move |window, cx| Tooltip::new(name).build(window, cx))
            .on_click(cx.listener(|this, _, _, cx| {
                this.shows_look = true;
                cx.notify();
            }))
            .child(
                widgets::stepped(frame.color, widgets::STEP)
                    .size_full()
                    .text_color(frame.text)
                    .children(picture)
                    .child(flowers)
                    .child(bottom),
            )
    }

    /// How the instance is going to look, with buttons to change that.
    fn preview(&self, cx: &mut Context<Self>) -> Div {
        let texts = texts(cx);
        let frame = FrameLook::quiet(self.frame, cx);
        let picture = self.pictures.get(&self.drawn(cx));
        let picture = picture.map(|picture| {
            img(picture.clone())
                .absolute()
                .top(px(17.))
                .left(px(17.))
                .w(px(472.))
                .h(px(400.))
        });
        let flowers = widgets::flowers_of(self.flower, None, 0, FLOWERS, cx)
            .absolute()
            .top(px(360.))
            .left(px((PREVIEW - FLOWERS.0) / 2.));
        let name = self.shown_name(cx);
        let frames = Frame::ALL.into_iter().map(|frame| {
            let color = look(cx).frame(frame);
            let choose = cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.frame = frame;
                this.draw(cx);
            });
            let is_chosen = frame == self.frame;
            swatch(
                ("frame", frame as usize),
                texts.frame_color(frame),
                is_chosen,
                cx,
            )
            .bg(color)
            .on_click(choose)
        });
        let flower_buttons = Flower::ALL.into_iter().map(|flower| {
            let choose = cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.flower = flower;
                cx.notify();
            });
            let is_chosen = flower == self.flower;
            // Six parts are the side, and the flower leans to the left.
            let petals = one_flower(flower, 4., &look(cx).flower_box);
            let drawn = widgets::blocks(petals).size(px(24.)).ml(px(4.));
            swatch(
                ("flower", flower as usize),
                texts.flower_color(flower),
                is_chosen,
                cx,
            )
            .bg(look(cx).card)
            .child(drawn)
            .on_click(choose)
        });
        let choices = |name: &'static str, buttons: Vec<Button>| {
            widgets::row(cx)
                .h(px(48.))
                .child(
                    div()
                        .w(px(70.))
                        .flex_none()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(name),
                )
                .child(widgets::row(cx).gap(px(10.)).children(buttons))
        };
        widgets::stepped(frame.color, widgets::STEP)
            .flex_none()
            .w(px(PREVIEW))
            .pt(px(446.))
            .pb(px(28.))
            .px(px(30.))
            .text_color(frame.text)
            .children(picture)
            .child(flowers)
            .child(
                widgets::row(cx)
                    .gap(px(10.))
                    .child(widgets::heading(26., name).flex_1().min_w_0().truncate())
                    .child(
                        widgets::icon_button(
                            "hide-look",
                            IconName::Close,
                            texts.common.close,
                            px(34.),
                        )
                        .bg(look(cx).panel)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.shows_look = false;
                            cx.notify();
                        })),
                    ),
            )
            .when(self.store.read(cx).making.creating.is_none(), |it| {
                it.child(choices(texts.common.frame, frames.collect()))
                    .child(choices(texts.common.flower, flower_buttons.collect()))
            })
    }

    /// Draws the window in the chosen frame, unless it's there already.
    fn draw(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        let key = self.drawn(cx);
        // Starting it again would cancel it, and the page is shown again many times until it's done.
        let is_drawing = self.drawing.as_ref().is_some_and(|(it, _)| *it == key);
        if is_drawing || self.pictures.contains_key(&key) {
            return;
        }
        let light = if key.is_dark {
            Daylight::Night
        } else {
            Daylight::Day
        };
        let shape = if key.is_big {
            WindowShape::New
        } else {
            WindowShape::Card
        };
        let forb = self.store.read(cx).forb.clone();
        let draw = async move { pictures::drawn(forb.new_window(shape, key.frame, light).await) };
        let task = ui::run(cx, draw, move |this, picture, _| {
            this.pictures.extend(picture.map(|it| (key, it)));
        });
        self.drawing = Some((key, task));
    }

    /// What replaces the form until the instance is ready.
    fn creating(&self, creating: &Creating, cx: &App) -> Div {
        let texts = texts(cx);
        let store = self.store.read(cx);
        let fraction = store
            .tasks
            .preparing(&creating.version_id)
            .and_then(|task| task.fraction());

        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(
                div()
                    .child(widgets::heading(20., creating.name.clone()).truncate())
                    .child(widgets::note(
                        texts.version_line(&creating.version_id, creating.loader.as_ref()),
                        cx,
                    )),
            )
            .child(
                Progress::new("creating")
                    .color(look(cx).accent)
                    .loading(fraction.is_none())
                    .value(fraction.unwrap_or(0.) as f32 * 100.),
            )
            .child(widgets::quiet(texts.new_instance.creating_hint, cx))
            .child(
                widgets::row(cx).child(
                    Button::new("cancel")
                        .label(texts.common.cancel)
                        .on_click(on_store(Store::cancel_creating)),
                ),
            )
    }
}

/// Everything that's named on the left and chosen on the right.
fn line(name: &'static str, control: impl IntoElement, cx: &App) -> Div {
    widgets::row(cx)
        .min_h(px(77.))
        .py(px(16.))
        .border_t_1()
        .border_color(look(cx).hairline)
        .child(
            div()
                .w(at_least(px(112.)))
                .flex_none()
                .font_weight(FontWeight::SEMIBOLD)
                .child(name),
        )
        .child(div().flex_1().min_w_0().child(control))
}

/// The button that closes the page.
fn cancel(cx: &App) -> Div {
    let button = Button::new("close-form")
        .label(texts(cx).common.cancel)
        .on_click(on_store(|store, cx| store.close(&Page::NewInstance, cx)));
    widgets::other_button(button, cx)
}

/// A square button for a colour or flower.
fn swatch(id: (&'static str, usize), name: &'static str, is_chosen: bool, cx: &App) -> Button {
    let look = look(cx);
    let ring = |color, width| BoxShadow {
        color,
        offset: point(px(0.), px(0.)),
        blur_radius: px(0.),
        spread_radius: px(width),
        inset: false,
    };
    Button::new(id)
        .size(px(36.))
        .p_0()
        .border_0()
        .rounded(RADIUS)
        .selected(is_chosen)
        .tooltip(name)
        .accessibility_label(name)
        .when(is_chosen, |it| {
            it.shadow(vec![ring(look.accent, 4.), ring(look.panel, 2.)])
        })
}

impl Render for NewInstancePage {
    /// Draws the start, and what belongs to the chosen one.
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let texts = texts(cx);
        if !self.pictures.contains_key(&self.drawn(cx)) {
            self.draw(cx);
        }
        let store = self.store.read(cx);
        let (from, is_creating) = (store.navigation.new_from, store.making.creating.is_some());
        let header = widgets::header(texts.common.new_instance, cx);
        let card = widgets::card(cx).px(px(22.)).pt(px(17.));
        let starts = div()
            .flex_none()
            .child(widgets::subtitle(texts.new_instance.start_from))
            .child(self.starts(cx).pt(px(10.)).pb(px(19.)));
        if from == NewFrom::Modpacks && !is_creating {
            let store = &self.store;
            let browser = self
                .browser
                .get_or_insert_with(|| cx.new(|cx| Browser::new(store, None, window, cx)));
            let browser = div().flex_1().min_h_0().child(browser.clone());
            let card = card.flex_1().min_h_0().flex().flex_col();
            return widgets::fixed_page(header).child(card.child(starts).child(browser));
        }

        let body = match &self.store.read(cx).making.creating {
            Some(creating) => self.creating(creating, cx),
            None => {
                let form = match from {
                    NewFrom::File => self.file_form(cx),
                    NewFrom::Launchers => import(self.store.read(cx), cx),
                    NewFrom::Nothing | NewFrom::Modpacks => self.form(cx),
                };
                // Alone in a big window, its fields would be very long.
                let form = if from == NewFrom::Launchers {
                    form
                } else {
                    widgets::narrow(widgets::FORM_WIDTH, form, cx)
                };
                div().child(starts).child(form)
            }
        };
        // What a modpack looks like is chosen later.
        let has_look = from == NewFrom::Nothing || is_creating;
        let preview = (has_look && self.shows_look).then(|| self.preview(cx));
        let body = if has_look && !self.shows_look {
            let small = widgets::row(cx)
                .flex_1()
                .items_start()
                .justify_center()
                .py(px(10.))
                .child(self.small_card(cx));
            let both = div().flex().gap(px(24.));
            let starts_width = at_least(START) * 4. + px(30.);
            if widgets::content_size(window).width >= starts_width + CARD_SPACE {
                let left = body
                    .min_w_0()
                    .max_w(widgets::FORM_WIDTH.max(starts_width) + px(22.));
                both.flex_row_dir(cx).child(left.w_full()).child(small)
            } else {
                both.flex_col().child(body).child(small)
            }
        } else {
            body
        };
        let is_wide = widgets::content_size(window).width >= at_least(LEAST_WIDE);
        let body = card.pb(px(24.)).child(body);
        let cards = div().flex().gap(widgets::GAP);
        let cards = if is_wide {
            cards
                .flex_row_dir(cx)
                .items_stretch()
                .min_h_full()
                .child(body.flex_1().min_w_0())
        } else {
            cards.flex_col().items_center().child(body.w_full())
        };
        let cards = div()
            .id(("new-instance", from as usize))
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .child(cards.children(preview));
        widgets::fixed_page(header).child(cards)
    }
}
