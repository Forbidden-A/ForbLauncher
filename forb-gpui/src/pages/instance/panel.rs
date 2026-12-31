//! The panels below an instance's window, small ones and a large one.

use forb_core::{FileKind, Panel, PlayState};
use gpui_kit::{
    assets::IconName,
    base::{LayoutDirection, LogicalStyledExt},
    component::{
        ActiveTheme, Icon, Sizable,
        button::Button,
        menu::{DropdownMenu, PopupMenuItem},
    },
    *,
};

use super::{InstancePage, Large, session::SessionView};
use crate::{
    from_website,
    log_view::LogView,
    pages::{FilesPage, PlacesPage, ScreenshotsPage, files::WantsToBrowse, worlds::Shows},
    texts::{Texts, texts},
    theme::{RADIUS, look, text_size},
    ui::{self, on_store},
    widgets,
};

/// How high the buttons of a panel are.
const BUTTON: Pixels = px(32.);

/// How much space a panel has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Space {
    Narrow,
    Wide,
    /// Everything below the top bar.
    Large,
}

/// What's in a panel, which stays when the panel moves.
#[derive(Clone)]
pub(super) enum PanelView {
    Files(Entity<FilesPage>),
    Places(Entity<PlacesPage>),
    Screenshots(Entity<ScreenshotsPage>),
    Log(Entity<LogView>),
    Session(Entity<SessionView>),
}

impl PanelView {
    /// Tells the panel how much space it has.
    fn set_space(&self, space: Space, window: &mut Window, cx: &mut App) {
        match self {
            Self::Files(it) => it.update(cx, |it, cx| it.set_space(space, window, cx)),
            Self::Places(it) => it.update(cx, |it, cx| it.set_space(space, cx)),
            Self::Screenshots(it) => it.update(cx, |it, cx| it.set_space(space, cx)),
            Self::Log(it) => it.update(cx, |it, cx| it.set_space(space, cx)),
            Self::Session(it) => it.update(cx, |it, cx| it.set_space(space, cx)),
        }
    }

    /// What's next to the title, e.g., how many there are.
    fn about(&self, is_running: bool, cx: &App) -> Option<String> {
        let count = match self {
            Self::Files(it) => it.read(cx).count(),
            Self::Places(it) => it.read(cx).count(),
            Self::Screenshots(it) => it.read(cx).count(),
            Self::Log(_) => return is_running.then(|| texts(cx).instance.live.to_owned()),
            Self::Session(it) => return it.read(cx).about(cx),
        };
        count.map(|it| it.to_string())
    }

    /// The panel as something to draw.
    fn element(&self) -> AnyElement {
        match self {
            Self::Files(it) => it.clone().into_any_element(),
            Self::Places(it) => it.clone().into_any_element(),
            Self::Screenshots(it) => it.clone().into_any_element(),
            Self::Log(it) => it.clone().into_any_element(),
            Self::Session(it) => it.clone().into_any_element(),
        }
    }
}

/// The title of a panel.
pub(super) fn panel_name(panel: Panel, is_running: bool, texts: &Texts) -> &'static str {
    match panel {
        Panel::Mods => texts.common.mods,
        Panel::ResourcePacks => texts.common.resource_packs,
        Panel::Shaders => texts.common.shaders,
        Panel::Worlds => texts.common.worlds,
        Panel::Servers => texts.common.servers,
        Panel::Screenshots => texts.common.screenshots,
        Panel::Log => texts.instance.log,
        Panel::Session if is_running => texts.instance.while_you_play,
        Panel::Session => texts.instance.last_session,
    }
}

/// The icon of a panel.
fn panel_icon(panel: Panel) -> IconName {
    match panel {
        Panel::Mods => IconName::Puzzle,
        Panel::ResourcePacks => IconName::Image,
        Panel::Shaders => IconName::Sun,
        Panel::Worlds => IconName::Globe,
        Panel::Servers => IconName::Server,
        Panel::Screenshots => IconName::Camera,
        Panel::Log => IconName::ScrollText,
        Panel::Session => IconName::Activity,
    }
}

/// The panel that the player is moving, by its place.
#[derive(Debug, Clone, Copy)]
struct MovedPanel(usize);

/// What's under the pointer while a panel moves.
struct MovedTitle(SharedString);

impl Render for MovedTitle {
    /// Draws a small card with the panel's name.
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        widgets::card(cx)
            .w(px(220.))
            .h(px(120.))
            .p(px(18.))
            .child(widgets::heading(15., self.0.clone()).text_color(cx.theme().foreground))
    }
}

impl InstancePage {
    /// The view of `panel`, made on the first look.
    pub(super) fn view(
        &mut self,
        panel: Panel,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> PanelView {
        if let Some(view) = self.views.get(&panel) {
            return view.clone();
        }
        let (store, id) = (&self.store, self.id.clone());
        let mut files = |kind| {
            let files = cx.new(|cx| FilesPage::new(store, self.id.clone(), kind, window, cx));
            let project = crate::pages::files::project_kind(kind);
            cx.subscribe_in(
                &files,
                window,
                move |this, _, _: &WantsToBrowse, window, cx| {
                    this.open_large(Some(Large::Browse(project, panel)), window, cx);
                },
            )
            .detach();
            PanelView::Files(files)
        };
        let view = match panel {
            Panel::Mods => files(FileKind::Mod),
            Panel::ResourcePacks => files(FileKind::ResourcePack),
            Panel::Shaders => files(FileKind::Shader),
            Panel::Worlds => PanelView::Places(
                cx.new(|cx| PlacesPage::new(store, id, Shows::Worlds, window, cx)),
            ),
            Panel::Servers => PanelView::Places(
                cx.new(|cx| PlacesPage::new(store, id, Shows::Servers, window, cx)),
            ),
            Panel::Screenshots => PanelView::Screenshots(
                cx.new(|cx| ScreenshotsPage::new(store, Some(id), window, cx)),
            ),
            Panel::Log => PanelView::Log(cx.new(|cx| LogView::new(store, id, window, cx))),
            Panel::Session => PanelView::Session(cx.new(|cx| SessionView::new(store, id, cx))),
        };
        self.views.insert(panel, view.clone());
        view
    }

    /// The panel at `place`.
    pub(super) fn small_panel(
        &mut self,
        place: usize,
        panel: Panel,
        space: Space,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let view = self.view(panel, window, cx);
        view.set_space(space, window, cx);
        let is_running = self.is_running(cx);
        let name = panel_name(panel, is_running, texts(cx));
        let grip = div()
            .id(("move-panel", place))
            .flex_none()
            .cursor_grab()
            .text_color(cx.theme().muted_foreground)
            .role(Role::Button)
            .aria_label(texts(cx).instance.move_panel)
            .child(Icon::new(IconName::GripVertical).with_size(px(16.)))
            .on_drag(MovedPanel(place), move |_, _, _, cx| {
                cx.new(|_| MovedTitle(name.into()))
            });
        let large = widgets::icon_button(
            ("open-large", place),
            IconName::Maximize2,
            texts(cx).instance.open_large,
            BUTTON,
        )
        .on_click(cx.listener(move |this, _, window, cx| {
            this.open_large(Some(Large::Panel(panel)), window, cx);
        }));
        let header = self
            .panel_header(Some(place), panel, &view, space, cx)
            .child(large);
        let green = look(cx).green;
        widgets::card(cx)
            .flex()
            .flex_col()
            .px(px(16.))
            .pt(px(12.))
            .pb(px(8.))
            .drag_over::<MovedPanel>(move |it, _, _, _| {
                it.border_2().border_dashed().border_color(green)
            })
            .on_drop(cx.listener(move |this, moved: &MovedPanel, _, cx| {
                this.move_panel(moved.0, place, cx);
            }))
            .child(
                widgets::row(cx)
                    .flex_none()
                    .mb(px(10.))
                    .gap(px(8.))
                    .child(grip)
                    .child(header),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .child(view.element()),
            )
    }

    /// The panel that fills the tab.
    pub(super) fn large_panel(
        &mut self,
        panel: Panel,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let view = self.view(panel, window, cx);
        view.set_space(Space::Large, window, cx);
        let header = self.panel_header(None, panel, &view, Space::Large, cx);
        self.large_card(header, view.element(), cx)
    }

    /// A card with `header` and an arrow at its start that leads back.
    pub(super) fn large_card(
        &self,
        header: Div,
        body: impl IntoElement,
        cx: &mut Context<Self>,
    ) -> Div {
        let icon = if LayoutDirection::global(cx).is_rtl() {
            IconName::ArrowRight
        } else {
            IconName::ArrowLeft
        };
        let back = widgets::icon_button("go-back", icon, texts(cx).common.make_small, BUTTON)
            .on_click(cx.listener(|this, _, window, cx| {
                this.go_back(window, cx);
            }));
        widgets::card(cx)
            .size_full()
            .flex()
            .flex_col()
            .px(px(20.))
            .pt(px(14.))
            .pb(px(12.))
            .child(
                widgets::row(cx)
                    .flex_none()
                    .mb(px(12.))
                    .gap(px(8.))
                    .child(back)
                    .child(header),
            )
            .child(div().flex_1().min_h_0().child(body))
    }

    /// The title, which is a menu, and what can be done with the panel.
    fn panel_header(
        &self,
        place: Option<usize>,
        panel: Panel,
        view: &PanelView,
        space: Space,
        cx: &mut Context<Self>,
    ) -> Div {
        let is_running = self.is_running(cx);
        let about = view.about(is_running, cx);
        let tools = match view {
            PanelView::Files(it) => Some(it.update(cx, |it, cx| it.tools(cx)).into_any_element()),
            PanelView::Screenshots(it) if space == Space::Large => {
                let tools = it.update(cx, |it, cx| it.tools(cx));
                tools.map(IntoElement::into_any_element)
            }
            _ => None,
        };
        widgets::row(cx)
            .flex_1()
            .min_w_0()
            .gap(px(8.))
            .child(self.panel_title(place, panel, is_running, cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(widgets::note(about.unwrap_or_default(), cx).truncate()),
            )
            .children(tools)
            .children(self.stop_button(panel, space, cx))
            .children(self.add_button(panel, space, cx))
    }

    /// The title, which is also a menu with the other panels.
    fn panel_title(
        &self,
        place: Option<usize>,
        panel: Panel,
        is_running: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let texts = texts(cx);
        let name = panel_name(panel, is_running, texts);
        let view = cx.weak_entity();
        let panels = self.panels(cx);
        Button::new(("panel-title", place.unwrap_or(forb_core::Panels::COUNT)))
            .h(BUTTON)
            .ps(px(10.), cx)
            .pe(px(8.), cx)
            .flex_none()
            .border_0()
            .accessibility_label((texts.instance.show_something_else)(name))
            .child(widgets::heading(14.5, name))
            .child(Icon::new(IconName::ChevronDown).with_size(px(14.)))
            .dropdown_menu(move |menu, _, cx| {
                Panel::ALL.into_iter().fold(menu, |menu, other| {
                    let swaps =
                        place.is_some_and(|it| other != panel && panels.is_elsewhere(other, it));
                    let view = view.clone();
                    let item = menu_line(other, is_running, other == panel, swaps, cx)
                        .checked(other == panel)
                        .on_click(move |_, window, cx| {
                            let _ = view.update(cx, |this, cx| match place {
                                Some(place) => this.show_panel(place, other, cx),
                                None => {
                                    this.open_large(Some(Large::Panel(other)), window, cx);
                                }
                            });
                        });
                    menu.item(item)
                })
            })
    }

    /// The button that stops the game, for the enlarged session that hides the one on the sign.
    fn stop_button(&self, panel: Panel, space: Space, cx: &App) -> Option<Button> {
        let store = self.store.read(cx);
        let can_stop = store.play_state(&self.id) == PlayState::Running;
        let id = self.id.clone();
        (panel == Panel::Session && space == Space::Large && can_stop).then(|| {
            Button::new("stop-session")
                .label(texts(cx).common.stop)
                .on_click(on_store(move |store, cx| store.stop(&id, cx)))
        })
    }

    /// The button that adds something to the panel, if the player can do that.
    fn add_button(&self, panel: Panel, space: Space, cx: &mut Context<Self>) -> Option<AnyElement> {
        let texts = texts(cx);
        let kind = match panel {
            Panel::Mods => FileKind::Mod,
            Panel::ResourcePacks => FileKind::ResourcePack,
            Panel::Shaders => FileKind::Shader,
            Panel::Worlds | Panel::Servers => {
                let Some(PanelView::Places(places)) = self.views.get(&panel).cloned() else {
                    return None;
                };
                let name = if panel == Panel::Worlds {
                    texts.instance.add_world
                } else {
                    texts.common.add_server
                };
                let button = add(panel, name, space, texts).on_click(move |_, window, cx| {
                    PlacesPage::add(&places, window, cx);
                });
                return Some(button.into_any_element());
            }
            Panel::Screenshots | Panel::Log | Panel::Session => return None,
        };
        let (view, id) = (cx.weak_entity(), self.id.clone());
        let project = crate::pages::files::project_kind(kind);
        let button = add(panel, texts.common.add, space, texts).dropdown_menu(move |menu, _, _| {
            let (view, added, website) = (view.clone(), id.clone(), id.clone());
            menu.item(ui::item(texts.common.browse_online, move |window, cx| {
                let _ = view.update(cx, |this, cx| {
                    this.open_large(Some(Large::Browse(project, panel)), window, cx);
                });
            }))
            .item(ui::store_item(
                texts.instance.add_files,
                move |store, cx| {
                    store.choose_files_to_add(&added, cx);
                },
            ))
            .item(ui::item(texts.common.from_website, move |window, cx| {
                from_website::show(website.clone(), window, cx);
            }))
        });
        Some(button.into_any_element())
    }

    /// Shows another panel in this place.
    fn show_panel(&self, place: usize, panel: Panel, cx: &mut Context<Self>) {
        let (id, panels) = (self.id.clone(), self.panels(cx).with(place, panel));
        self.store.update(cx, |store, cx| {
            store.run_command(
                cx,
                move |forb| async move { forb.set_panels(&id, panels).await },
            );
        });
    }

    /// Swaps the panel at `from` with the one at `to`.
    fn move_panel(&self, from: usize, to: usize, cx: &mut Context<Self>) {
        let Some(moved) = self.panels(cx).all().get(from).copied() else {
            return;
        };
        if from != to {
            self.show_panel(to, moved, cx);
        }
    }

    /// Whether the instance's own game runs.
    pub(super) fn is_running(&self, cx: &App) -> bool {
        self.store.read(cx).play_state(&self.id) == PlayState::Running
    }
}

/// A button that adds something, only a plus where there's no space.
fn add(panel: Panel, name: &'static str, space: Space, texts: &Texts) -> Button {
    let id = ("add-to-panel", panel as usize);
    if space == Space::Narrow {
        return widgets::icon_button(id, IconName::Plus, name, BUTTON);
    }
    Button::new(id)
        .h(BUTTON)
        .px(px(12.))
        .border_0()
        .rounded(RADIUS)
        .font_weight(FontWeight::SEMIBOLD)
        .icon(Icon::new(IconName::Plus))
        .label(texts.common.add)
        .accessibility_label(name)
}

/// A panel in the menu, with a check if it's shown now and a note if it only swaps places.
fn menu_line(
    panel: Panel,
    is_running: bool,
    is_current: bool,
    swaps: bool,
    cx: &App,
) -> PopupMenuItem {
    let texts = texts(cx);
    let name = panel_name(panel, is_running, texts);
    let icon = panel_icon(panel);
    if !swaps && !is_current {
        return PopupMenuItem::new(name).icon(Icon::new(icon));
    }
    PopupMenuItem::element(move |_, cx| {
        widgets::row(cx)
            .w_full()
            .min_w(px(190.))
            .gap(px(8.))
            .child(div().flex_1().child(name))
            // The menu's own check only shows for items without an icon.
            .children(is_current.then(|| Icon::new(IconName::Check).with_size(px(14.))))
            .children(swaps.then(|| {
                widgets::row(cx)
                    .gap(px(5.))
                    .text_size(text_size(12.))
                    .text_color(cx.theme().muted_foreground)
                    .child(Icon::new(IconName::ArrowLeftRight).with_size(px(13.)))
                    .child(texts.instance.swaps)
            }))
    })
    .icon(Icon::new(icon))
    .accessibility_label(name)
}
