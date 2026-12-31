//! The skins that the player keeps, and adding more of them.

use std::{fs, mem, sync::Arc};

use forb_core::{Camera, Forb, ForbError, ForbResult, Frame, SavedSkin, Skin, draw_player};
use gpui_kit::{
    assets,
    base::LogicalStyledExt,
    component::{Icon, Sizable, button::Button},
    *,
};

use super::{
    SkinsPage,
    pose::{PITCH, SHARPNESS, sharp},
    view::{TITLE_LINE, worn_mark},
};
use crate::{
    pictures,
    texts::texts,
    theme::{RADIUS, look},
    ui::{self, Wanted},
    widgets::{self, FrameLook},
};

/// How wide and high the picture of a saved skin is.
pub(super) const SMALL: (f32, f32) = (150., 270.);
/// How big a pixel of a saved skin is.
const SMALL_UNIT: f32 = 6.75;
/// How far a saved skin is turned.
const SMALL_YAW: f32 = 0.35;

/// A skin in the player's collection.
pub(super) struct Saved {
    pub(super) skin: SavedSkin,
    /// What's in its file.
    pub(super) content: Skin,
    /// How the skin looks on a figure, or `None` if it couldn't be drawn.
    pub(super) picture: Option<Arc<RenderImage>>,
}

impl SkinsPage {
    /// Loads the collection and draws a picture of each skin.
    pub(super) fn load_saved(&mut self, cx: &mut Context<Self>) {
        let forb = self.store.read(cx).forb.clone();
        let camera = Camera {
            yaw: SMALL_YAW,
            pitch: PITCH,
            unit: SMALL_UNIT * SHARPNESS,
            shift: (0., 0.),
            size: sharp(SMALL),
        };
        let saved = async move {
            let saved = forb.saved_skins().await.unwrap_or_default().into_iter();
            let saved = saved.filter_map(|skin| {
                let png = fs::read(&skin.path).ok()?;
                let slim = skin.slim;
                let content = Skin { png, slim };
                let picture = draw_player(Some(&content), None, camera);
                Some(Saved {
                    skin,
                    content,
                    picture: picture.and_then(pictures::drawn),
                })
            });
            saved.collect::<Vec<_>>()
        };
        ui::run(cx, saved, |this, saved, cx| {
            let old = mem::replace(&mut this.saved, saved);
            for old in old.into_iter().filter_map(|it| it.picture) {
                cx.drop_image(old, None);
            }
            this.compare();
        })
        .detach();
    }

    /// Shows a skin that has to be found first.
    pub(super) fn find<F>(&self, work: impl FnOnce(Forb) -> F, cx: &mut Context<Self>)
    where
        F: Future<Output = ForbResult<Option<Skin>>> + Send + 'static,
    {
        ui::run(
            cx,
            work(self.store.read(cx).forb.clone()),
            |this, found, cx| match found {
                Ok(Some(skin)) => {
                    this.show(skin, cx);
                    this.load_saved(cx);
                }
                Ok(None) => ui::show_problem(ForbError::NoSkin, cx),
                Err(error) => ui::show_problem(error, cx),
            },
        )
        .detach();
    }

    /// Lets the player add a skin from a file.
    pub(super) fn choose_file(&self, cx: &mut Context<Self>) {
        ui::choose_one(Wanted::File, cx, |this, path, cx| {
            let name = path.file_stem().unwrap_or_default().to_string_lossy();
            // The collection notes slim skins in the name of their file.
            let name = name
                .trim_end_matches(".slim")
                .replace(['.', ':', '\\'], " ");
            let read = move |forb: Forb| async move {
                let skin = forb.read_skin(&path).await?;
                forb.save_skin(&name, &skin).await?;
                Ok(Some(skin))
            };
            this.find(read, cx);
        });
    }

    /// Asks for a name to keep the shown skin under.
    pub(super) fn ask_to_save(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(skin) = self.shown.clone() else {
            return;
        };
        let texts = texts(cx);
        let save = ui::on_choice(cx, move |this: &mut Self, name: String, _, cx| {
            let (forb, skin) = (this.store.read(cx).forb.clone(), skin.clone());
            this.change_saved(async move { forb.save_skin(&name, &skin).await }, cx);
        });
        ui::ask_text(
            texts.skins.keep_skin,
            None,
            "",
            texts.common.save,
            save,
            window,
            cx,
        );
    }

    /// Asks for the new name of a saved skin.
    pub(super) fn ask_to_rename(
        &self,
        skin: SavedSkin,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (texts, name) = (texts(cx), skin.name.clone());
        let rename = ui::on_choice(cx, move |this: &mut Self, name: String, _, cx| {
            let (forb, skin) = (this.store.read(cx).forb.clone(), skin.clone());
            this.change_saved(async move { forb.rename_skin(&skin, &name).await }, cx);
        });
        ui::ask_text(
            texts.common.rename,
            None,
            &name,
            texts.common.save,
            rename,
            window,
            cx,
        );
    }

    /// Changes the collection, then reads it again.
    fn change_saved(
        &self,
        work: impl Future<Output = ForbResult<()>> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        ui::run(cx, work, |this, changed, cx| match changed {
            Ok(()) => this.load_saved(cx),
            Err(error) => ui::show_problem(error, cx),
        })
        .detach();
    }

    /// Moves a saved skin to the Trash.
    pub(super) fn delete(&self, skin: SavedSkin, cx: &mut Context<Self>) {
        let forb = self.store.read(cx).forb.clone();
        self.change_saved(async move { forb.delete_skin(&skin).await }, cx);
    }

    /// Asks whose skin to show.
    pub(super) fn ask_for_player(&self, window: &mut Window, cx: &mut Context<Self>) {
        let (texts, view) = (texts(cx), cx.weak_entity());
        let show = move |name: String, _: &mut Window, cx: &mut App| {
            let _ = view.update(cx, |this: &mut Self, cx| {
                this.find(move |forb| async move { forb.skin_of(&name).await }, cx);
            });
        };
        let hint = Some(texts.skins.player_name_hint.into());
        ui::ask_text(
            texts.skins.copy_skin,
            hint,
            "",
            texts.skins.show,
            show,
            window,
            cx,
        );
    }

    /// The player's skins, where a click tries one on.
    pub(super) fn collection(&self, cx: &mut Context<Self>) -> Div {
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

        let saved = &self.saved[index];
        let frame_kind = Frame::ALL[index % Frame::ALL.len()];
        let frame = FrameLook::quiet(frame_kind, cx);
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
            .child(self.saved_menu(index, cx));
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

    /// The menu of a saved skin, which renames or deletes it.
    fn saved_menu(&self, index: usize, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let texts = texts(cx);
        let (view, saved_skin) = (cx.weak_entity(), self.saved[index].skin.clone());
        let name = saved_skin.name.clone();
        ui::more_menu(("skin-menu", index), Some(&name), cx, move |menu, _, _| {
            let (view, skin) = (view.clone(), saved_skin.clone());
            let (renaming, renamed) = (view.clone(), saved_skin.clone());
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
        })
    }
}
