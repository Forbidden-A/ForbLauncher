//! The settings for the network, and what Forb tells others about itself.

use forb_core::{NetworkSettings, TypedNetwork};
use gpui_kit::{
    component::{
        Sizable,
        button::Button,
        input::{Input, InputEvent, InputState},
    },
    *,
};

use super::{SettingsPage, looks::MENU};
use crate::{
    texts::texts,
    ui::{self},
    widgets,
};

/// Wide enough for the ID of an app at Microsoft.
const ID: Pixels = px(330.);

/// The fields where the player types something about the network.
pub(super) struct NetworkFields {
    pub(super) proxy: Entity<InputState>,
    pub(super) downloads: Entity<InputState>,
    curseforge_key: Entity<InputState>,
    user_agent: Entity<InputState>,
    microsoft_app: Entity<InputState>,
    discord_app: Entity<InputState>,
    _changes: [Subscription; 6],
}

impl NetworkFields {
    /// Creates the fields with what's in the settings, where empty ones show what Forb uses.
    pub(super) fn new(
        settings: NetworkSettings,
        window: &mut Window,
        cx: &mut Context<SettingsPage>,
    ) -> Self {
        let texts = texts(cx);
        let mut field = |value: Option<String>, hint: &'static str| {
            ui::line(value.unwrap_or_default(), hint, window, cx)
        };
        let key = settings.curseforge_key.map(|it| it.expose().to_owned());
        let downloads = settings.downloads.map(|it| it.to_string());
        let discord_app = NetworkSettings::DISCORD_APP.unwrap_or_default();

        let proxy = field(settings.proxy, texts.settings.proxy_none);
        let downloads = field(downloads, texts.settings.downloads_automatic);
        let curseforge_key = field(key, "");
        let user_agent = field(settings.user_agent, NetworkSettings::USER_AGENT);
        let microsoft_app = field(settings.microsoft_app, NetworkSettings::MICROSOFT_APP);
        let discord_app = field(settings.discord_app, discord_app);
        curseforge_key.update(cx, |it, cx| it.set_masked(true, window, cx));

        let fields = [
            &proxy,
            &downloads,
            &curseforge_key,
            &user_agent,
            &microsoft_app,
            &discord_app,
        ];
        let changes = fields
            .map(|field| cx.subscribe(field, |this, _, event, cx| this.network_changed(event, cx)));
        Self {
            proxy,
            downloads,
            curseforge_key,
            user_agent,
            microsoft_app,
            discord_app,
            _changes: changes,
        }
    }
}

impl SettingsPage {
    /// Uses what the player typed about the network, and marks what's wrong.
    fn network_changed(&mut self, event: &InputEvent, cx: &mut Context<Self>) {
        if !matches!(event, InputEvent::Change) {
            return;
        }
        let mut network = self.store.read(cx).settings.network.clone();
        self.wrong_network = network.read_typed(TypedNetwork {
            proxy: &ui::text_of(&self.network.proxy, cx),
            downloads: &ui::text_of(&self.network.downloads, cx),
            curseforge_key: &ui::text_of(&self.network.curseforge_key, cx),
            user_agent: &ui::text_of(&self.network.user_agent, cx),
            microsoft_app: &ui::text_of(&self.network.microsoft_app, cx),
            discord_app: &ui::text_of(&self.network.discord_app, cx),
        });
        let old = &self.store.read(cx).settings.network;
        if network != *old {
            // The rest counts right away.
            self.needs_restart |=
                (&network.proxy, network.downloads) != (&old.proxy, old.downloads);
            self.store.update(cx, |store, cx| {
                store.change_settings(cx, |it| it.network = network);
            });
        }
        cx.notify();
    }

    /// How Forb gets things from the internet.
    pub(super) fn internet_section(&self, cx: &App) -> Div {
        let texts = texts(cx);
        let restart = self.needs_restart.then(|| {
            let restart = Button::new("restart-now")
                .small()
                .label(texts.common.restart)
                .on_click(|_, _, cx| ui::restart(cx));
            widgets::setting(texts.settings.after_restart, None, restart, cx)
        });
        let wrong = self.wrong_network;
        let rows = [
            widgets::checked_setting(
                texts.settings.proxy,
                texts.settings.proxy_hint,
                wrong.proxy.then(|| texts.settings.proxy_wrong.into()),
                field(Input::new(&self.network.proxy)),
                cx,
            ),
            widgets::checked_setting(
                texts.settings.downloads_at_once,
                texts.settings.downloads_hint,
                wrong
                    .downloads
                    .then(|| (texts.settings.downloads_wrong)(NetworkSettings::MOST_DOWNLOADS)),
                field(Input::new(&self.network.downloads)),
                cx,
            ),
            widgets::checked_setting(
                texts.settings.curseforge_key,
                texts.settings.curseforge_key_hint,
                wrong
                    .curseforge_key
                    .then(|| texts.settings.curseforge_key_wrong.into()),
                field(Input::new(&self.network.curseforge_key).mask_toggle()),
                cx,
            ),
        ];
        self.sections
            .section(texts.settings.internet, rows.into_iter().chain(restart))
    }

    /// What Forb tells others about itself.
    pub(super) fn advanced_section(&self, cx: &App) -> Div {
        let texts = texts(cx);
        let wrong = self.wrong_network;
        let row = |name, hint, wrong: Option<&'static str>, input| {
            let wrong = wrong.map(Into::into);
            let input = field(Input::new(input)).w(ID);
            widgets::checked_setting(name, hint, wrong, input, cx)
        };
        let rows = [
            row(
                texts.settings.user_agent,
                texts.settings.user_agent_hint,
                wrong.user_agent.then_some(texts.settings.user_agent_wrong),
                &self.network.user_agent,
            ),
            row(
                texts.settings.microsoft_app,
                texts.settings.microsoft_app_hint,
                wrong.microsoft_app.then_some(texts.settings.app_wrong),
                &self.network.microsoft_app,
            ),
            row(
                texts.settings.discord_app,
                texts.settings.discord_app_hint,
                wrong.discord_app.then_some(texts.settings.app_wrong),
                &self.network.discord_app,
            ),
        ];
        self.sections.section(texts.settings.advanced, rows)
    }
}

/// A field at the end of a setting's line.
pub(super) fn field(input: Input) -> Div {
    let input = input.h(widgets::CONTROL_HEIGHT);
    div().w(MENU).text_left().child(input)
}
