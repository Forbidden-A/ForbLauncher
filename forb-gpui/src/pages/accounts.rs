//! The page with the player's accounts.

use forb_core::{Account, SignInStep};
use gpui_kit::{
    component::{
        ActiveTheme, IconName,
        button::{Button, ButtonVariants},
        input::{Input, InputEvent, InputState},
        spinner::Spinner,
    },
    *,
};

use crate::{
    full_text::full_text,
    store::{Page, Store},
    texts::texts,
    theme::{RADIUS, look, text_size},
    ui::{self, on_store},
    widgets,
};

/// The accounts that can play, and the name for playing offline.
pub(crate) struct AccountsPage {
    store: Entity<Store>,
    offline_name: Entity<InputState>,
    _subscriptions: [Subscription; 2],
}

impl AccountsPage {
    /// Creates the page.
    pub(crate) fn new(store: &Entity<Store>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let name = store.read(cx).settings.launcher.offline_name.clone();
        let offline_name = ui::line(name.unwrap_or_default(), "Player", window, cx);
        let subscriptions = [
            cx.observe(store, |_, _, cx| cx.notify()),
            cx.subscribe(&offline_name, |this, field, event, cx| {
                if matches!(event, InputEvent::Change) {
                    let name = ui::typed(&field, cx);
                    this.store.update(cx, |store, cx| {
                        store.change_settings(cx, |it| it.launcher.offline_name = name);
                    });
                }
            }),
        ];
        Self {
            store: store.clone(),
            offline_name,
            _subscriptions: subscriptions,
        }
    }
}

impl Render for AccountsPage {
    /// Draws the accounts and the sign-in.
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        accounts(self.store.read(cx), &self.offline_name, cx)
    }
}

/// Every account, and the sign-in that adds one.
fn accounts(
    store: &Store,
    offline_name: &Entity<InputState>,
    cx: &App,
) -> impl IntoElement + use<> {
    let texts = texts(cx);
    let offline_name = Input::new(offline_name).h(widgets::CONTROL_HEIGHT);
    let accounts = &store.accounts.accounts;
    let rows = accounts
        .iter()
        .enumerate()
        .map(|(index, account)| account_row(index, account, store, cx));
    let rows = div().flex().flex_col().children(rows);

    let below = match &store.accounts.sign_in {
        Some(step) => sign_in(step, cx).into_any_element(),
        None => {
            let add = Button::new("add-account").on_click(on_store(Store::sign_in));
            let add = if accounts.is_empty() {
                widgets::main_button(add.label(texts.common.sign_in), cx).into_any_element()
            } else {
                let add = add.icon(IconName::Plus).label(texts.common.add_account);
                add.into_any_element()
            };
            div()
                .flex()
                .flex_col()
                .gap(px(16.))
                .children(
                    accounts
                        .is_empty()
                        .then(|| widgets::quiet(texts.accounts.sign_in_about, cx)),
                )
                .child(widgets::row(cx).child(add))
                .into_any_element()
        }
    };

    let body = div()
        .flex()
        .flex_col()
        .gap(px(20.))
        .child(rows)
        .child(below)
        .child(widgets::setting(
            texts.common.offline_name,
            Some(texts.accounts.offline_name_hint.into()),
            div().w(px(190.)).text_left().child(offline_name),
            cx,
        ));
    let header = widgets::header(texts.common.accounts, cx);
    widgets::page(
        "accounts",
        header,
        widgets::narrow(widgets::FORM_WIDTH, body, cx),
        cx,
    )
}

/// One account, with what can be done with it.
fn account_row(index: usize, account: &Account, store: &Store, cx: &App) -> impl IntoElement {
    let texts = texts(cx);
    let is_default = store.accounts.selected.as_ref() == Some(&account.id);
    let status = if is_default {
        widgets::row(cx)
            .gap(px(7.))
            .child(widgets::dot(look(cx).green))
            .child(texts.accounts.is_default)
            .into_any_element()
    } else {
        let id = account.id.clone();
        Button::new(("make-default", index))
            .label(texts.accounts.make_default)
            .on_click(on_store(move |store, cx| store.select_account(&id, cx)))
            .into_any_element()
    };
    let id = account.id.clone();
    let skins = Button::new(("account-skins", index))
        .label(texts.common.skins)
        .on_click(move |_, _, cx| {
            Store::global(cx).update(cx, |store, cx| {
                store.dress(Some(id.clone()), cx);
                store.open(Page::Skins, cx);
            });
        });
    let id = account.id.clone();
    let sign_out = Button::new(("sign-out", index))
        .label(texts.accounts.sign_out)
        .on_click(on_store(move |store, cx| store.sign_out(&id, cx)));

    let ended = store.has_ended_session(&account.id).then(|| {
        Button::new(("sign-in-again", index))
            .primary()
            .label(texts.common.sign_in)
            .tooltip(texts.common.session_ended)
            .on_click(on_store(Store::sign_in))
    });

    widgets::row(cx)
        .h(px(60.).max(text_size(52.)))
        .gap(px(12.))
        .border_b_1()
        .border_color(look(cx).hairline)
        .child(widgets::player_head(account, px(34.), cx))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .font_weight(FontWeight::SEMIBOLD)
                .child(full_text(account.name.clone())),
        )
        .children(ended)
        .child(status)
        .child(skins)
        .child(sign_out)
}

/// What the player has to do next to sign in, or that Forb is working on it.
fn sign_in(step: &SignInStep, cx: &App) -> impl IntoElement {
    let texts = texts(cx);
    let cancel = Button::new("cancel-sign-in")
        .label(texts.common.cancel)
        .on_click(on_store(Store::cancel_sign_in));
    let steps = div().flex().flex_col().gap(px(16.));

    let SignInStep::WaitingForPlayer { code, url, .. } = step else {
        let text = match step {
            SignInStep::Finishing => texts.accounts.sign_in_finishing,
            _ => texts.common.loading,
        };
        return steps
            .child(
                widgets::row(cx)
                    .gap(px(10.))
                    .child(Spinner::new())
                    .child(text),
            )
            .child(widgets::row(cx).child(cancel));
    };

    let open = Button::new("open-sign-in")
        .primary()
        .icon(IconName::ExternalLink)
        .label(texts.accounts.copy_and_open)
        .on_click({
            let (code, url) = (code.clone(), url.clone());
            move |_, _, cx| {
                ui::copy_text(code.clone(), cx);
                cx.open_url(&url);
            }
        });
    steps
        .child(widgets::paragraph((texts.accounts.sign_in_steps)(url), cx))
        .child(
            widgets::row(cx).child(
                div()
                    .px(px(18.))
                    .py(px(10.))
                    .rounded(RADIUS)
                    .bg(look(cx).well)
                    .font_family(cx.theme().mono_font_family.clone())
                    .text_size(text_size(28.))
                    .child(code.clone()),
            ),
        )
        .child(widgets::row(cx).gap(px(8.)).child(open).child(cancel))
        .child(
            widgets::row(cx)
                .gap(px(10.))
                .text_size(text_size(12.))
                .text_color(cx.theme().muted_foreground)
                .child(Spinner::new())
                .child(texts.accounts.sign_in_waiting),
        )
}
