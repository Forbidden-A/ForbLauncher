//! Resource packs and shaders.

use forb_core::{FileKind, InstanceContent};
use gpui_kit::{
    assets::IconName,
    component::{
        Disableable, Icon, Sizable,
        button::{Button, ButtonVariants},
        switch::Switch,
    },
    prelude::FluentBuilder,
    *,
};

use super::{FilesPage, browse_button, filled, nothing, tile};
use crate::{
    full_text::full_text, give_packs, pages::instance::panel::Space, texts::texts, theme::look, ui,
    widgets,
};

impl FilesPage {
    /// The resource packs or shaders.
    pub(super) fn packs(&self, content: &InstanceContent, cx: &mut Context<Self>) -> Div {
        let texts = texts(cx);
        let (packs, empty) = if self.kind == FileKind::Shader {
            (&content.shaders, texts.no_shaders)
        } else {
            (&content.resource_packs, texts.no_resource_packs)
        };
        let updates = self.updates(cx);
        if packs.is_empty() {
            return nothing(empty, cx).child(browse_button(cx));
        }

        let is_large = self.space == Space::Large;
        let wanted = ui::text_of(&self.search, cx).to_lowercase();
        let packs = packs
            .iter()
            .filter(|it| it.name.to_lowercase().contains(&wanted));
        let rows: Vec<_> = packs
            .enumerate()
            .map(|(index, pack)| {
                let update = updates
                    .get(&pack.path)
                    .filter(|_| is_large)
                    .map(|it| self.update_button(index, it, cx));
                let path = pack.path.clone();
                let clicked = pack.path.clone();
                let is_selected = self.selected.contains(&pack.path);
                let description = pack.description.clone();
                let switch = Switch::new(("pack", index))
                    .disabled(self.is_searching(cx))
                    .checked(pack.on)
                    .accessibility_label(pack.name.clone())
                    .on_change(cx.listener(move |this, on: &bool, _, cx| {
                        this.switch_files(vec![path.clone()], *on, cx);
                    }));
                let path = pack.path.clone();
                let remove = Button::new(("remove-pack", index))
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(IconName::Trash))
                    .tooltip(texts.move_to_trash)
                    .accessibility_label(texts.move_to_trash)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.ask_to_remove(vec![path.clone()], window, cx);
                    }));
                let given = pack.path.clone();
                let give = Button::new(("give-pack", index))
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(IconName::CopyPlus))
                    .tooltip(texts.give_packs)
                    .accessibility_label(texts.give_packs)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        give_packs::ask(&this.id, vec![given.clone()], window, cx);
                    }));
                let group = SharedString::from(format!("pack-{index}"));
                widgets::list_row(cx)
                    .id(("pack-row", index))
                    .group(group.clone())
                    .when(is_selected, |it| it.bg(look(cx).selected))
                    .when(is_large, |it| {
                        it.on_click(cx.listener(move |this, _, _, cx| {
                            this.toggle_selected(&clicked, cx);
                        }))
                    })
                    .child(tile(&pack.name, None, pack.on, cx))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .when(!pack.on, |it| it.opacity(0.55))
                            .child(
                                div()
                                    .truncate()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(full_text(pack.name.clone())),
                            )
                            .children(description.map(|it| widgets::first_line(&it, cx))),
                    )
                    .children(update)
                    .child(
                        widgets::row(cx)
                            .flex_none()
                            .gap(px(2.))
                            .invisible()
                            .group_hover(group, |it| it.visible())
                            .child(give)
                            .child(remove),
                    )
                    .child(switch)
            })
            .collect();
        if rows.is_empty() {
            return nothing(texts.nothing_found, cx);
        }
        filled().child(
            div()
                .id("packs")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .children(rows),
        )
    }
}
