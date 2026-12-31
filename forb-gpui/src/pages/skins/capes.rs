//! The capes that the account can wear.

use gpui_kit::{
    component::{Sizable, button::Button, spinner::Spinner, switch::Switch},
    prelude::FluentBuilder,
    *,
};

use super::{
    SkinsPage,
    view::{CAPES_WIDTH, TITLE_LINE, worn_mark},
};
use crate::{
    full_text::full_text,
    store::Store,
    texts::texts,
    theme::{RADIUS, look},
    ui,
    widgets::{self},
};

/// How big the picture of a cape is.
const CAPE: Size<Pixels> = size(px(45.), px(72.));

impl SkinsPage {
    /// What the account can wear on its back, or why that's not known, with the capes next to
    /// each other if it `is_wide`.
    pub(super) fn capes(&self, is_wide: bool, cx: &mut Context<Self>) -> Div {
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

        let capes = looks.capes.iter();
        let cape_names = capes.map(|it| (Some(it.id.clone()), SharedString::from(&it.name)));
        let cape_choices = [(None, texts.skins.no_cape.into())]
            .into_iter()
            .chain(cape_names);
        let capes = cape_choices
            .enumerate()
            .map(|(index, (id, name))| self.cape_row(index, id, name, is_wide, cx));
        let capes: Vec<_> = capes.collect();
        if is_wide {
            let capes = widgets::row(cx).flex_wrap().gap(px(6.)).children(capes);
            return part.child(capes);
        }
        part.gap(px(6.)).children(capes)
    }

    /// One cape, or "no cape" without an ID, where a click shows it on the figure.
    fn cape_row(
        &self,
        index: usize,
        id: Option<String>,
        name: SharedString,
        is_wide: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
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
        let current = (id == self.worn_cape()).then(|| worn_mark(cx));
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
    }
}
