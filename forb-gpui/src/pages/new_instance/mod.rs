//! The page that makes a new instance, from nothing, a modpack, a file or another launcher.

mod form;
mod look;

use std::{collections::HashMap, sync::Arc};

use forb_core::{
    Flower, Frame, IncludedVersions, Instance, Kit, Loader, LoaderKind, LoaderVersion,
};
use gpui_kit::{
    assets,
    base::{IndexPath, LogicalStyledExt},
    component::{
        Icon, Selectable, Sizable,
        button::Button,
        input::{InputEvent, InputState},
        progress::Progress,
        select::{SelectEvent, SelectState},
        slider::{SliderEvent, SliderState},
    },
    *,
};

use super::import::import;
use crate::{
    browser::Browser,
    full_text::full_text,
    names::Names,
    settings_form::{DEFAULT_MEMORY, memory_slider},
    store::{Creating, NewDetails, NewFrom, Store},
    texts::texts,
    theme::{at_least, look},
    ui::{self, on_store},
    widgets::{self},
};
use look::Drawn;

/// In a window that's narrower, the preview is below the form.
const LEAST_WIDE: Pixels = px(1180.);
/// The small card is next to the form if there's this much space besides the four buttons for
/// where the instance comes from.
const CARD_SPACE: Pixels = px(350.);

/// How wide the buttons for where it comes from are, in every case.
const START: Pixels = px(138.);

type Versions = Names;

/// The form that makes an instance, for everything that it can be made from.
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
    has_versions: bool,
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
                if !this.has_versions {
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
            has_versions: false,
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
        self.has_versions = true;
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
