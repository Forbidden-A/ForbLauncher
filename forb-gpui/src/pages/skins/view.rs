//! The parts of the page.

use forb_core::{Flower, Frame};
use gpui_kit::{
    assets,
    base::LogicalStyledExt,
    component::{
        Icon, IconName, Sizable, button::Button, menu::DropdownMenu, slider::Slider,
        spinner::Spinner, switch::Switch, tooltip::Tooltip,
    },
    prelude::FluentBuilder,
    *,
};

use super::{FIGURE, SMALL, SkinsPage};
use crate::{
    full_text::full_text,
    store::Store,
    tabs::TOP_BAR,
    texts::texts,
    theme::{RADIUS, look, text_size},
    ui,
    widgets::{self, FrameLook},
};

/// How high the lines above capes and saved skins are, so that both start alike.
const TITLE_LINE: Pixels = px(32.);
/// How wide the card with the figure is.
const STAGE_WIDTH: f32 = 336.;
/// How wide and high the window behind the figure is, and the least height in a low window.
const WINDOW: (f32, f32) = (316., 440.);
const LEAST_HEIGHT: f32 = 230.;
/// How much of the page's height everything else needs.
const AROUND_WINDOW: f32 = 315.;
/// Where the window and the picture of the figure start.
const STAGE_TOP: Pixels = px(10.);
/// How far below the window's edge the figure is cut off, behind the flowers.
const FEET: f32 = 8.;
/// How far the wheel turns until the figure is about three times as big.
const ZOOM_WAY: f32 = 400.;
/// How many flowers grow in front of the figure.
const FLOWERS: usize = 17;
/// How wide the card with the capes is.
const CAPES_WIDTH: Pixels = px(284.);
/// How big the picture of a cape is.
const CAPE: Size<Pixels> = size(px(45.), px(72.));

impl SkinsPage {
    /// The player in front of a window, with what changes them.
    fn stage(&self, cx: &mut Context<Self>) -> Div {
        let texts = texts(cx);
        let frame = FrameLook::quiet(Frame::Green, cx);
        let height = f32::from(self.height) - AROUND_WINDOW;
        let height = height.clamp(LEAST_HEIGHT, WINDOW.1);
        let scale = height / WINDOW.1;
        let width = WINDOW.0 * scale;
        let left = (STAGE_WIDTH - width) / 2.;
        let picture = self.window.as_ref().map(|(_, it)| {
            img(it.clone())
                .absolute()
                .top(STAGE_TOP)
                .left(px(left))
                .w(px(width))
                .h(px(height))
        });
        let box_width = width + 8.;
        let flowers = widgets::flowers_of(Flower::Yellow, None, FLOWERS, (box_width, 72.), cx)
            .absolute()
            .top(px(height - 40.))
            .left(px(left - 4.));

        let slim = self.shown.as_ref().is_some_and(|it| it.slim);
        let choose = ui::on_choice(cx, |this: &mut Self, slim, _, cx| {
            if let Some(skin) = &mut this.shown {
                skin.slim = slim;
            }
            this.compare();
            this.draw(cx);
        });
        let arms = [
            (false, texts.skins.wide_arms.into()),
            (true, texts.skins.slim_arms.into()),
        ];
        let has_skin = self.shown.is_some();
        let arms = has_skin.then(|| widgets::choices("arms", arms, slim, choose, cx));
        let turns = self.figure.is_some() && self.spins(cx);
        let speed = turns.then(|| self.speed(cx));
        // In a higher card, the buttons stay at the bottom.
        let middle = widgets::row(cx)
            .mt_auto()
            .h(px(38.))
            .gap(px(12.))
            .children(arms)
            .children(speed);
        widgets::stepped(frame.color, widgets::STEP)
            .flex_none()
            .w(px(STAGE_WIDTH))
            .pt(px(height + 34.))
            .pb(px(17.))
            .px(px(20.))
            .text_color(frame.text)
            .flex()
            .flex_col()
            .gap(px(9.))
            .children(picture)
            .child(self.figure(scale, height + FEET, cx))
            .child(flowers)
            .child(
                widgets::row(cx)
                    .gap(px(10.))
                    .child(
                        widgets::heading(20., self.shown_name(cx))
                            .flex_1()
                            .min_w_0()
                            .truncate(),
                    )
                    .children(self.figure.is_some().then(|| self.spin_button(cx))),
            )
            .child(middle)
            .child(self.zoom_line(cx))
            .child(self.apply(cx))
    }

    /// The name of the skin that's shown, or else of the account.
    fn shown_name(&self, cx: &App) -> SharedString {
        if let Some(saved) = self.chosen.and_then(|it| self.saved.get(it)) {
            return SharedString::from(&saved.skin.name);
        }
        let accounts = &self.store.read(cx).accounts.accounts;
        let account = accounts
            .iter()
            .find(|it| Some(&it.id) == self.account.as_ref());
        account.map(|it| (&it.name).into()).unwrap_or_default()
    }

    /// The figure in a part of the card with this `height`, which turns when it's dragged and
    /// gets bigger with the wheel.
    fn figure(&self, scale: f32, height: f32, cx: &mut Context<Self>) -> Stateful<Div> {
        let cursor = if self.dragged.is_some() {
            CursorStyle::ClosedHand
        } else {
            CursorStyle::OpenHand
        };
        let view = cx.weak_entity();
        let measure = canvas(
            move |bounds, _, cx| {
                let _ = view.update(cx, |this, _| this.place = bounds);
            },
            |_, (), _, _| {},
        );
        let stage = div()
            .relative()
            .flex_none()
            .w(px(FIGURE.0 * scale))
            .h(px(FIGURE.1 * scale))
            .child(measure.absolute().inset_0());
        let figure = div()
            .id("figure")
            .absolute()
            .top(STAGE_TOP)
            .left_0()
            .w_full()
            .h(px(height))
            .overflow_hidden()
            .flex()
            .justify_center()
            .cursor(cursor)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    this.dragged = Some(event.position);
                    cx.notify();
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.drop_figure(cx)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.drop_figure(cx)),
            )
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                let Some(before) = this.dragged.filter(|_| event.dragging()) else {
                    return;
                };
                this.dragged = Some(event.position);
                let way = event.position - before;
                this.pose.turn((way.x.into(), way.y.into()));
                cx.notify();
            }))
            .on_scroll(cx.listener(|this, event: &ScrollEvent, window, cx| {
                let way = event.delta.pixel_delta(window.line_height()).y;
                let times = (f32::from(way) / ZOOM_WAY).exp();
                this.zoom(times, event.position, window, cx);
            }))
            .on_pinch(cx.listener(|this, event: &PinchEvent, window, cx| {
                this.zoom(1. + event.delta, event.position, window, cx);
            }));
        match &self.figure {
            Some(picture) => figure.child(stage.child(img(picture.clone()).size_full())),
            None if self.is_loading() => figure.items_center().child(Spinner::new()),
            None => figure,
        }
    }

    /// Whether it isn't known yet what the account wears.
    fn is_loading(&self) -> bool {
        self.account.is_some() && self.looks.is_none()
    }

    /// The button that lets the figure turn or stops it.
    fn spin_button(&self, cx: &mut Context<Self>) -> Button {
        let texts = texts(cx);
        let spins = self.spins(cx);
        let (icon, name) = if spins {
            (Icon::new(IconName::Pause), texts.skins.stop_spinning)
        } else {
            (Icon::new(assets::IconName::Rotate3d), texts.skins.spin)
        };
        Button::new("spin")
            .h(px(34.))
            .px(px(12.))
            .border_0()
            .bg(look(cx).panel)
            .font_weight(FontWeight::SEMIBOLD)
            .icon(icon.with_size(px(16.)))
            .label(name)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.spins = Some(!spins);
                this.spinning = None;
                cx.notify();
            }))
    }

    /// How fast the figure spins.
    fn speed(&self, cx: &App) -> impl IntoElement + use<> {
        let name = texts(cx).skins.spin_speed;
        div()
            .id("spin-speed")
            .flex_1()
            .tooltip(move |window, cx| Tooltip::new(name).build(window, cx))
            .child(Slider::new(&self.speed).accessibility_label(name))
    }

    /// How big the figure is, in a line that's also there without one.
    fn zoom_line(&self, cx: &App) -> Div {
        let name = texts(cx).skins.skin_zoom;
        let line = widgets::row(cx).h(px(24.)).gap(px(12.));
        if self.figure.is_none() {
            return line;
        }
        let slider = div()
            .id("skin-zoom")
            .flex_1()
            .tooltip(move |window, cx| Tooltip::new(name).build(window, cx))
            .child(Slider::new(&self.zoom).accessibility_label(name));
        line.child(Icon::new(assets::IconName::ZoomIn).with_size(px(18.)))
            .child(slider)
    }

    /// The button that gives the account what's shown, and the one that goes back.
    fn apply(&self, cx: &mut Context<Self>) -> Div {
        let texts = texts(cx);
        let is_new = self.has_new_skin() || self.has_new_cape();
        let is_worn = self.shown.is_some() && !is_new && self.worn().is_some();
        if is_worn {
            let frame = FrameLook::quiet(Frame::Green, cx);
            return widgets::row(cx)
                .h(px(42.))
                .justify_center()
                .gap(px(8.))
                .rounded(RADIUS)
                .bg(frame.button.edge)
                .font_weight(FontWeight::SEMIBOLD)
                .child(Icon::new(IconName::Check).with_size(px(16.)))
                .child(texts.skins.skin_worn);
        }
        let can_apply = is_new && self.account.is_some() && !self.is_loading();
        let apply = Button::new("wear-skin")
            .w_full()
            .icon(IconName::Check)
            .label(texts.skins.wear_skin)
            .loading(self.working)
            .on_click(cx.listener(|this, _, window, cx| this.wear(window, cx)));
        let undo = (is_new && self.worn().is_some()).then(|| {
            let icon = assets::IconName::Undo2;
            widgets::icon_button("undo-looks", icon, texts.skins.undo_looks, px(42.))
                .bg(look(cx).panel)
                .on_click(cx.listener(|this, _, _, cx| this.undo(cx)))
        });
        widgets::row(cx)
            .gap(px(8.))
            .child(widgets::main_button_if(can_apply, apply, cx).flex_1())
            .children(undo)
    }

    /// The player's skins, where a click tries one on.
    fn collection(&self, cx: &mut Context<Self>) -> Div {
        let texts = texts(cx);
        let button = |id, icon: assets::IconName, name: &'static str| {
            Button::new(id)
                .h(px(32.))
                .px(px(12.))
                .flex_none()
                .border_0()
                .font_weight(FontWeight::SEMIBOLD)
                .icon(Icon::new(icon).with_size(px(16.)))
                .label(name)
        };
        let is_unsaved = self.shown.is_some() && self.chosen.is_none();
        let keep = is_unsaved.then(|| {
            button("save-skin", assets::IconName::Plus, texts.skins.keep_skin)
                .on_click(cx.listener(|this, _, window, cx| this.ask_to_save(window, cx)))
        });
        let file = button("skin-file", assets::IconName::FileUp, texts.skins.add_file)
            .on_click(cx.listener(|this, _, _, cx| this.choose_file(cx)));
        let player = button(
            "skin-player",
            assets::IconName::UserSearch,
            texts.skins.copy_skin,
        )
        .on_click(cx.listener(|this, _, window, cx| this.ask_for_player(window, cx)));
        let title = widgets::row(cx)
            .flex_wrap()
            .gap(px(8.))
            .min_h(TITLE_LINE)
            .mb(px(12.))
            .child(widgets::subtitle(texts.skins.my_skins).flex_1())
            .children(keep)
            .child(file)
            .child(player);
        let saved = (0..self.saved.len()).map(|it| self.saved_skin(it, cx).into_any_element());
        let saved: Vec<_> = saved.collect();
        let empty = saved
            .is_empty()
            .then(|| widgets::quiet(texts.skins.no_skins, cx));
        let saved = widgets::row(cx)
            .items_start()
            .flex_wrap()
            .gap(px(10.))
            .children(saved);
        div().child(title).children(empty).child(saved)
    }

    /// One saved skin with its menu.
    fn saved_skin(&self, index: usize, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        const PICTURE: Size<Pixels> = size(px(160.), px(158.));

        let texts = texts(cx);
        let saved = &self.saved[index];
        let chosen_frame = Frame::ALL[index % Frame::ALL.len()];
        let frame = FrameLook::quiet(chosen_frame, cx);
        let is_shown = self.chosen == Some(index);
        let player = saved.picture.clone().map(|picture| {
            // It only shows down to the waist.
            img(picture)
                .absolute()
                .top(px(-8.))
                .left((PICTURE.width - px(SMALL.0)) / 2.)
                .w(px(SMALL.0))
                .h(px(SMALL.1))
        });
        let picture = div()
            .relative()
            .w(PICTURE.width)
            .h(PICTURE.height)
            .overflow_hidden()
            .rounded(RADIUS)
            .bg(white().opacity(if look(cx).dark { 0.1 } else { 0.45 }))
            .children(player);
        let is_current = self.current == Some(index);
        let current = is_current.then(|| worn_mark(cx));
        let (view, removed) = (cx.weak_entity(), saved.skin.clone());
        let menu = ui::more_menu(
            ("skin-menu", index),
            Some(&saved.skin.name),
            cx,
            move |menu, _, _| {
                let (view, skin) = (view.clone(), removed.clone());
                let (renaming, renamed) = (view.clone(), removed.clone());
                menu.item(ui::item(texts.common.rename, move |window, cx| {
                    let skin = renamed.clone();
                    let _ = renaming.update(cx, |this: &mut Self, cx| {
                        this.ask_to_rename(skin, window, cx);
                    });
                }))
                .item(
                    ui::item(texts.common.move_to_trash, move |window, cx| {
                        let (view, skin) = (view.clone(), skin.clone());
                        let names = [skin.name.clone()];
                        let work = move |_: &mut Window, cx: &mut App| {
                            let skin = skin.clone();
                            let _ = view.update(cx, |this: &mut Self, cx| this.delete(skin, cx));
                        };
                        ui::ask_to_trash(&names, work, window, cx);
                    })
                    .danger(),
                )
            },
        );
        let name = widgets::row(cx)
            .w(PICTURE.width)
            .h(px(40.))
            .ps(px(6.), cx)
            .gap(px(4.))
            .child(
                widgets::heading(15., saved.skin.name.clone())
                    .flex_1()
                    .min_w_0()
                    .truncate(),
            )
            .children(current)
            .child(menu);
        let card = widgets::stepped(frame.color, widgets::STEP)
            .p(px(8.))
            .text_color(frame.text)
            .child(picture)
            .child(name);
        let content = saved.content.clone();
        let edge = if is_shown {
            look(cx).accent
        } else {
            transparent_black()
        };
        widgets::stepped(edge, widgets::STEP)
            .id(("saved-skin", index))
            .p(px(4.))
            .cursor_pointer()
            .tab_index(0)
            .role(Role::Button)
            .aria_label(saved.skin.name.clone())
            .aria_selected(is_shown)
            .on_click(cx.listener(move |this, _, _, cx| this.show(content.clone(), cx)))
            .child(card)
    }

    /// What the account can wear on its back, or why that's not known, with the capes next to
    /// each other if it `is_wide`.
    fn capes(&self, is_wide: bool, cx: &mut Context<Self>) -> Div {
        let texts = texts(cx);
        let elytra = self.figure.is_some().then(|| {
            Switch::new("elytra")
                .small()
                .checked(self.has_elytra)
                .label(texts.skins.elytra)
                .on_change(cx.listener(|this, has: &bool, _, cx| this.show_elytra(*has, cx)))
        });
        let part = div().flex().flex_col().child(
            widgets::row(cx)
                .min_h(TITLE_LINE)
                .mb(px(12.))
                .child(widgets::subtitle(texts.skins.capes).flex_1())
                .children(elytra),
        );
        let looks = match (&self.account, &self.looks) {
            (None, _) => {
                let sign_in = Button::new("skins-sign-in")
                    .label(texts.common.sign_in)
                    .on_click(ui::on_store(Store::go_to_sign_in));
                return part
                    .gap(px(12.))
                    .child(widgets::quiet(texts.skins.skins_sign_in, cx))
                    .child(widgets::row(cx).child(sign_in));
            }
            (_, Some(Err(error))) => {
                let again = cx.listener(|this, _: &ClickEvent, _, cx| this.load(cx));
                return part.child(widgets::failed(texts.error(error), again, cx));
            }
            (_, None) => return part.child(Spinner::new()),
            (_, Some(Ok(looks))) => looks,
        };
        if looks.capes.is_empty() {
            return part.child(widgets::note(texts.skins.no_capes, cx));
        }

        let worn = self.worn_cape();
        let capes = looks.capes.iter();
        let cape_names = capes.map(|it| (Some(it.id.clone()), SharedString::from(&it.name)));
        let cape_choices = [(None, texts.skins.no_cape.into())]
            .into_iter()
            .chain(cape_names);
        let capes = cape_choices.enumerate().map(|(index, (id, name))| {
            let look = look(cx);
            let is_shown = self.cape == id;
            let side = match &id {
                Some(id) => {
                    let side = self.cape_sides.get(id).cloned();
                    div().children(side.map(|it| img(it).size_full()))
                }
                None => div()
                    .border_2()
                    .border_dashed()
                    .border_color(look.quiet_text),
            };
            let current = (id == worn).then(|| worn_mark(cx));
            widgets::row(cx)
                .id(("cape", index))
                .h(px(92.))
                .when(is_wide, |it| it.w(CAPES_WIDTH - px(28.)))
                .px(px(10.))
                .gap(px(14.))
                .rounded(RADIUS)
                .border_2()
                .border_color(if is_shown {
                    look.accent
                } else {
                    transparent_black()
                })
                .when(is_shown, |it| it.bg(look.selected))
                .when(!is_shown, |it| it.hover(|it| it.bg(look.card)))
                .cursor_pointer()
                .tab_index(0)
                .role(Role::Button)
                .aria_label(name.clone())
                .aria_selected(is_shown)
                .on_click(cx.listener(move |this, _, _, cx| this.choose_cape(id.clone(), cx)))
                .child(side.flex_none().w(CAPE.width).h(CAPE.height))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(full_text(name)),
                )
                .children(current)
        });
        if is_wide {
            let capes = widgets::row(cx).flex_wrap().gap(px(6.)).children(capes);
            return part.child(capes);
        }
        part.gap(px(6.)).children(capes)
    }

    /// Whose looks the page is about.
    fn wearer(&self, cx: &App) -> Option<Div> {
        let accounts = self.store.read(cx).accounts.accounts.clone();
        let chosen = self.account.clone()?;
        let wearer = accounts.iter().find(|it| it.id == chosen)?;
        let name = wearer.name.clone();
        let content = widgets::row(cx)
            .gap(px(8.))
            .child(widgets::player_head(wearer, px(26.), cx))
            .child(name.clone())
            .child(Icon::new(IconName::ChevronDown).with_size(px(16.)));
        let menu = Button::new("dressed")
            .accessibility_label(name)
            .child(content);
        let menu = widgets::header_button(menu, cx).px(px(8.));
        let menu = menu.dropdown_menu(move |menu, _, _| {
            accounts.iter().fold(menu, |menu, account| {
                let id = account.id.clone();
                let choose = move |store: &mut Store, cx: &mut Context<Store>| {
                    store.dress(Some(id.clone()), cx);
                };
                let is_chosen = account.id == chosen;
                menu.item(ui::account_item(account, choose).checked(is_chosen))
            })
        });
        Some(
            widgets::row(cx)
                .gap(px(10.))
                .child(texts(cx).skins.for_player)
                .child(menu),
        )
    }
}

impl Render for SkinsPage {
    /// Draws the figure, the capes and the collection.
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.height == px(0.) {
            self.height = widgets::content_size(window).height - TOP_BAR;
        }
        let is_free = self.spinning.is_none() && self.dragged.is_none();
        if is_free && self.figure.is_some() && self.spins(cx) && window.is_window_active() {
            self.spin(cx);
        } else if self.spinning.is_none() && self.figure.is_some() && self.pose != self.drawn {
            self.draw_next(cx);
        }
        self.draw_window(cx);

        let is_wide = widgets::is_wide(window);
        let header = widgets::header(texts(cx).common.skins, cx).children(self.wearer(cx));
        let stage = self.stage(cx);
        let collection = self.collection(cx);
        let capes = self.capes(!is_wide, cx);
        let padded = |it: Div| it.px(px(14.)).pt(px(14.)).pb(px(20.));
        let view = cx.weak_entity();
        // The bar for downloads takes some of it.
        let measure = canvas(
            move |bounds, _, cx| {
                let _ = view.update(cx, |this, cx| {
                    if this.height != bounds.size.height {
                        this.height = bounds.size.height;
                        cx.notify();
                    }
                });
            },
            |_, (), _, _| {},
        );
        let page = widgets::fixed_page(header)
            .relative()
            .child(measure.absolute().inset_0());
        if !is_wide {
            let first = div()
                .flex()
                .flex_row_dir(cx)
                .gap(widgets::GAP)
                .child(stage)
                .child(
                    // It's as high as the figure's card.
                    widgets::card(cx).flex_1().min_w_0().child(
                        div()
                            .id("collection")
                            .absolute()
                            .inset_0()
                            .overflow_y_scroll()
                            .child(padded(collection)),
                    ),
                );
            let all = div()
                .flex()
                .flex_col()
                .gap(widgets::GAP)
                .child(first)
                .child(widgets::card(cx).child(padded(capes)));
            let all = div()
                .id("skins")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .child(all);
            return page.child(all);
        }
        let scrolling = |id: &'static str, content: Div| {
            let content = div()
                .id(id)
                .size_full()
                .overflow_y_scroll()
                .child(padded(content));
            widgets::card(cx).h_full().child(content)
        };
        let columns = div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_row_dir(cx)
            .gap(widgets::GAP)
            .child(
                div()
                    .id("stage")
                    .flex_none()
                    .h_full()
                    .overflow_y_scroll()
                    .child(stage.min_h_full()),
            )
            .child(scrolling("collection", collection).flex_1().min_w_0())
            .child(scrolling("capes", capes).flex_none().w(CAPES_WIDTH));
        page.child(columns)
    }
}

/// The mark of the skin or cape that the account wears.
fn worn_mark(cx: &App) -> Div {
    widgets::row(cx)
        .gap(px(4.))
        .text_size(text_size(12.))
        .child(Icon::new(IconName::Check).with_size(px(14.)))
        .child(texts(cx).skins.skin_worn)
}
