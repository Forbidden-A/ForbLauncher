//! The page with the settings.

mod launcher;
mod lists;
mod looks;
mod network;
mod storage;
mod themes;

use std::{
    collections::{BTreeSet, HashMap},
    sync::Arc,
};

use forb_core::{
    Daylight, GameSettings, Kit, Preset, Settings, Storage, StoragePart, WrongNetwork,
};
use gpui_kit::{
    assets,
    base::LogicalStyledExt,
    component::{
        Icon, Selectable, Sizable,
        button::{Button, ButtonVariants},
        slider::{SliderEvent, SliderState},
    },
    prelude::FluentBuilder,
    *,
};

use crate::{
    dialogs,
    sections::Sections,
    settings_form::SettingsForm,
    store::Store,
    texts::texts,
    theme::{Look, RADIUS, look},
    ui::{self, on_store},
    widgets,
};
use looks::TEXT_SIZES;
use network::NetworkFields;

/// How far sections of a part are from each other.
const SECTION_GAP: Pixels = px(26.);

/// The parts of the page, each one with its own sections.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Part {
    Forb,
    Games,
    Presets,
    Storage,
}

impl Part {
    const ALL: [Self; 4] = [Self::Forb, Self::Games, Self::Presets, Self::Storage];

    /// The title of the part.
    fn name(self, cx: &App) -> &'static str {
        match self {
            Self::Forb => "Forb",
            Self::Games => texts(cx).settings.every_instance,
            Self::Presets => texts(cx).settings.presets,
            Self::Storage => texts(cx).settings.storage,
        }
    }

    /// The icon of the part.
    fn icon(self) -> assets::IconName {
        match self {
            Self::Forb => assets::IconName::Leaf,
            Self::Games => assets::IconName::Gamepad2,
            Self::Presets => assets::IconName::ListChecks,
            Self::Storage => assets::IconName::HardDrive,
        }
    }
}

/// Forb's own settings, and the ones that every instance starts from.
pub(crate) struct SettingsPage {
    store: Entity<Store>,
    part: Part,
    sections: Sections,
    text_size: Entity<SliderState>,
    form: Entity<SettingsForm>,
    /// What hears the changes of `form`.
    form_changed: Subscription,
    network: NetworkFields,
    /// What was typed there but can't be used.
    wrong_network: WrongNetwork,
    /// Whether something counts only after a restart.
    needs_restart: bool,
    /// The player's own themes with their colours.
    own_themes: Vec<(String, Look)>,
    /// Which themes are hidden, where `true` means the dark ones.
    closed_themes: BTreeSet<bool>,
    /// The small windows in the pictures of the themes, by the light.
    pictures: HashMap<Daylight, Arc<RenderImage>>,
    presets: Vec<Preset>,
    kits: Vec<Kit>,
    /// Whether new instances get the player's own options.
    has_defaults: bool,
    /// What takes how much space, or `None` until it was measured.
    storage: Option<Storage>,
    /// What's being deleted, to be downloaded again.
    freeing: Option<StoragePart>,
    /// Whether Forb's files are being moved to another folder.
    is_moving: bool,
    /// `Store::file_changes` when the lists were read last.
    file_changes: u64,
    /// The store's `own_themes.changes` when the lists were read last.
    theme_changes: u64,
    _subscriptions: [Subscription; 2],
}

impl SettingsPage {
    /// Creates the page with the current settings in its fields.
    pub(crate) fn new(store: &Entity<Store>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let settings = store.read(cx).settings.clone();
        let size = settings.appearance.text_size() as f32;
        let text_size = cx.new(|_| {
            SliderState::new()
                .min(TEXT_SIZES.0)
                .max(TEXT_SIZES.1)
                .step(1.)
                .default_value(size)
        });
        let sections = Sections::default();
        let (form, form_changed) = Self::form(settings.game, &sections, window, cx);

        let network = NetworkFields::new(settings.network, window, cx);
        let subscriptions = [
            cx.subscribe(&text_size, |_, _, event, cx| {
                if let SliderEvent::Change(value) = event {
                    let size = value.end() as u32;
                    let own = (size != 100).then_some(size);
                    change_settings(cx, |it| it.appearance.text_size = own);
                }
            }),
            cx.observe_in(store, window, |this, store, window, cx| {
                let theme_changes = store.read(cx).own_themes.changes;
                if this.theme_changes != theme_changes {
                    this.theme_changes = theme_changes;
                    this.read_lists(cx);
                }
                let changes = store.read(cx).file_changes;
                if this.file_changes != changes {
                    this.file_changes = changes;
                    this.read_lists(cx);
                }
                // The player can have changed the file.
                let game = &store.read(cx).settings.game;
                if game != this.form.read(cx).told() {
                    let form = Self::form(game.clone(), &this.sections, window, cx);
                    (this.form, this.form_changed) = form;
                }
                cx.notify();
            }),
        ];
        let page = Self {
            store: store.clone(),
            part: Part::Forb,
            sections,
            text_size,
            form,
            form_changed,
            network,
            wrong_network: WrongNetwork::default(),
            needs_restart: false,
            own_themes: Vec::new(),
            closed_themes: BTreeSet::new(),
            pictures: HashMap::new(),
            presets: Vec::new(),
            kits: Vec::new(),
            has_defaults: false,
            storage: None,
            freeing: None,
            is_moving: false,
            file_changes: store.read(cx).file_changes,
            theme_changes: store.read(cx).own_themes.changes,
            _subscriptions: subscriptions,
        };
        page.read_lists(cx);
        page.draw_themes(cx);
        page
    }

    /// The form with the settings of every game, and what hears its changes.
    fn form(
        settings: GameSettings,
        sections: &Sections,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Entity<SettingsForm>, Subscription) {
        let sections = sections.clone();
        let form = cx.new(|cx| SettingsForm::new(settings, None, sections, window, cx));
        let changed = cx.subscribe(&form, |this, _, game: &GameSettings, cx| {
            let game = game.clone();
            this.store.update(cx, |store, cx| {
                store.change_settings(cx, |it| it.game = game);
            });
        });
        (form, changed)
    }

    /// Shows the hints in the fields in the current language.
    pub(crate) fn change_language(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let texts = texts(cx);
        let hints = [
            (&self.network.proxy, texts.settings.proxy_none),
            (&self.network.downloads, texts.settings.downloads_automatic),
        ];
        for (field, hint) in hints {
            field.update(cx, |it, cx| it.set_placeholder(hint, window, cx));
        }
        let game = self.store.read(cx).settings.game.clone();
        let form = Self::form(game, &self.sections, window, cx);
        (self.form, self.form_changed) = form;
        cx.notify();
    }

    /// Shows another part from its top.
    fn show_part(&mut self, part: Part, cx: &mut Context<Self>) {
        self.part = part;
        self.sections.go_to_top();
        if part == Part::Storage {
            self.look_at_storage(cx);
        }
        cx.notify();
    }

    /// The names of the sections of the shown part.
    fn section_names(&self, cx: &App) -> Vec<SharedString> {
        let texts = texts(cx);
        let names = match self.part {
            Part::Forb => vec![
                texts.settings.theme,
                texts.common.window,
                texts.settings.text_part,
                texts.common.home,
                texts.settings.while_playing,
                texts.settings.safety,
                texts.settings.notifications,
                texts.settings.internet,
                texts.settings.advanced,
            ],
            Part::Games => self.form.read(cx).section_names(cx),
            Part::Presets => vec![
                texts.settings.presets,
                texts.settings.starter_kits,
                texts.settings.own_defaults,
            ],
            Part::Storage => vec![
                texts.settings.downloaded_files,
                texts.settings.folders_part,
                texts.settings.instances,
            ],
        };
        names.into_iter().map(Into::into).collect()
    }

    /// The parts, with links to what's in the shown one.
    fn navigation(&self, cx: &mut Context<Self>) -> Div {
        let look = look(cx);
        let links = self.sections.links(self.section_names(cx), cx);
        let links = links.pt(px(6.)).pb(px(10.));
        let parts = Part::ALL.into_iter().map(|part| {
            let is_current = part == self.part;
            Button::new(("settings-part", part as usize))
                .ghost()
                .w_full()
                .h(px(44.))
                .px(px(12.))
                .rounded(RADIUS)
                .when(is_current, |it| {
                    it.bg(look.selected).font_weight(FontWeight::SEMIBOLD)
                })
                .selected(is_current)
                .accessibility_label(part.name(cx))
                .on_click(cx.listener(move |this, _, _, cx| this.show_part(part, cx)))
                .child(
                    widgets::row(cx)
                        .size_full()
                        .gap(px(11.))
                        .child(Icon::new(part.icon()).with_size(px(18.)))
                        .child(part.name(cx)),
                )
                .into_any_element()
        });
        let mut rows: Vec<_> = parts.collect();
        rows.insert(self.part as usize + 1, links.into_any_element());
        widgets::card(cx)
            .flex_none()
            .w(px(212.))
            .px(px(12.))
            .py(px(14.))
            .children(rows)
    }
}

impl Render for SettingsPage {
    /// Draws the shown part, with the links to its sections if there's space.
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let texts = texts(cx);
        let is_wide = widgets::is_wide_for_text(window);
        let body = match self.part {
            Part::Forb => self.forb_part(cx),
            Part::Games => div()
                .child(widgets::note(texts.settings.every_instance_hint, cx).pb(px(20.)))
                .child(self.form.clone()),
            Part::Presets => self.presets_part(cx),
            Part::Storage => self.storage_part(cx),
        };
        let body = widgets::narrow(widgets::FORM_WIDTH, body, cx);
        let file = Button::new("settings-file")
            .label(texts.settings.open_settings_file)
            .on_click(on_store(|store, cx| {
                let file = store.forb.settings_file();
                if file.exists() {
                    ui::open_text(file, cx);
                } else {
                    cx.open_with_system(store.forb.data_folder());
                }
            }));
        let about = Button::new("about")
            .label(texts.common.about_forb)
            .on_click(|_, window, cx| dialogs::about::show(window, cx));
        let header = widgets::header(texts.common.settings, cx)
            .child(widgets::header_button(about, cx))
            .child(widgets::header_button(file, cx));
        let body = self.sections.page("settings").px(px(22.)).child(body);
        let body = widgets::card(cx).flex_1().min_w_0().min_h_0().child(body);
        let page = div().flex_1().min_h_0().flex().gap(widgets::GAP);
        let page = if is_wide {
            page.flex_row_dir(cx).child(self.navigation(cx)).child(body)
        } else {
            let choose = ui::on_choice(cx, |this: &mut Self, part, _, cx| this.show_part(part, cx));
            let names = Part::ALL.map(|it| (it, it.name(cx).into()));
            let parts = widgets::choices("settings-part", names, self.part, choose, cx);
            page.flex_col().child(parts).child(body)
        };
        widgets::fixed_page(header).child(page)
    }
}

/// Sections below each other, like their links.
fn in_order(sections: impl IntoIterator<Item = Div>) -> Div {
    div().flex().flex_col().gap(SECTION_GAP).children(sections)
}

/// Changes the settings and saves them soon.
fn change_settings(cx: &mut App, change: impl FnOnce(&mut Settings)) {
    Store::global(cx).update(cx, |store, cx| store.change_settings(cx, change));
}
