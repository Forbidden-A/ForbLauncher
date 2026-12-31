//! The tab with the settings.

use std::iter;

use forb_core::{AccountId, Channel, Forb, ForbResult, GameSettings, Instance, InstanceId};
use gpui_kit::{
    component::{
        input::{Input, InputEvent, InputState, Textarea, TextareaState},
        switch::Switch,
    },
    *,
};

use super::InstancePage;
use crate::{settings_form::SettingsForm, texts::texts, ui, widgets};

/// The fields of the settings, made again each time the settings are opened.
pub(super) struct Form {
    name: Entity<InputState>,
    notes: Entity<TextareaState>,
    settings: Entity<SettingsForm>,
    _subscriptions: [Subscription; 3],
}

impl InstancePage {
    /// Reads the instance's settings, notes and the presets.
    pub(super) fn read_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (forb, id) = (self.store.read(cx).forb.clone(), self.id.clone());
        let read = cx.background_spawn(async move {
            let settings = forb.instance_settings(&id).await?;
            let (notes, presets) = (forb.notes(&id).await?, forb.presets().await?);
            ForbResult::Ok((settings, notes, presets))
        });
        self._reading = cx.spawn_in(window, async move |this, cx| {
            let result = read.await;
            let _ = this.update_in(cx, |this, window, cx| match result {
                Ok((settings, notes, presets)) => {
                    this.presets = presets;
                    this.fill_form(settings, notes, window, cx);
                }
                Err(error) => ui::show_problem(error, cx),
            });
        });
    }

    /// Fills the fields with what was read.
    fn fill_form(
        &mut self,
        settings: GameSettings,
        notes: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let store = self.store.read(cx);
        let Some(instance) = store.instances.get(&self.id) else {
            return;
        };

        let (name, version_id) = (instance.name.clone(), instance.version_id.clone());
        let global = store.settings.game.clone();
        let name = ui::line(name, "", window, cx);
        let name_changes = cx.subscribe_in(&name, window, |this, field, event, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                this.save_name(cx);
                let instance = this.store.read(cx).instances.get(&this.id);
                let old = instance.map(|it| it.name.clone());
                if let Some(old) = old.filter(|_| ui::typed(field, cx).is_none()) {
                    field.update(cx, |field, cx| field.set_value(old, window, cx));
                }
            }
        });
        let sections = self.sections.clone();
        let settings = cx.new(|cx| SettingsForm::new(settings, Some(global), sections, window, cx));
        settings.update(cx, |form, cx| form.load_opinions(&self.id, &version_id, cx));
        let notes = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder(texts(cx).instance.notes_hint)
                .default_value(notes)
        });
        let note_changes = cx.subscribe(&notes, |this, notes, event, cx| {
            if matches!(event, InputEvent::Change) {
                let text = notes.read(cx).value().to_string();
                this.store
                    .update(cx, |store, cx| store.save_notes_soon(&this.id, text, cx));
            }
        });
        let setting_changes = cx.subscribe(&settings, |this, _, settings: &GameSettings, cx| {
            let settings = settings.clone();
            this.store.update(cx, |store, cx| {
                store.change_instance_settings(&this.id, settings, cx);
            });
        });
        self.form = Some(Form {
            name,
            notes,
            settings,
            _subscriptions: [setting_changes, note_changes, name_changes],
        });
        cx.notify();
    }

    /// Gives the instance the name in the field, unless that's empty or the old one.
    pub(super) fn save_name(&self, cx: &mut Context<Self>) {
        let Some(name) = self.form.as_ref().and_then(|it| ui::typed(&it.name, cx)) else {
            return;
        };
        self.store.update(cx, |store, cx| {
            let instance = store.instances.get(&self.id);
            if instance.is_some_and(|it| it.name != name) {
                store.rename(&self.id, name, cx);
            }
        });
    }

    /// The sections of the settings.
    pub(super) fn settings(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let texts = texts(cx);
        let body = widgets::row(cx).size_full().items_stretch().gap(px(24.));
        let Some(form) = &self.form else {
            return body;
        };

        let sandboxed = form.settings.read(cx).is_sandboxed();
        let name = div().w(px(240.)).child(Input::new(&form.name));
        let notes = div().child(Textarea::new(&form.notes).h(px(120.)));
        let notes = self.sections.section(texts.instance.notes, [notes]);
        let name = widgets::setting(texts.common.name, None, name, cx);
        let general_rows = [name, self.organisation(cx)];
        let general = self.sections.section(texts.instance.general, general_rows);
        let settings = div()
            .child(form.settings.clone())
            .children(sandboxed.then(|| self.dismissed(cx)).flatten());
        let links = widgets::is_wide_for_text(window).then(|| {
            let names = [texts.instance.general, texts.instance.notes].into_iter();
            let names = names.chain(form.settings.read(cx).section_names(cx));
            let links = self.sections.links(names.map(Into::into).collect(), cx);
            links.w(px(180.)).flex_none().pt(px(14.))
        });
        let form = div().flex().flex_col().gap(px(26.));
        let form = form.child(general).child(notes).child(settings);
        let form = widgets::narrow(widgets::FORM_WIDTH, form, cx);
        let page = self.sections.page("instance-settings").child(form);
        body.children(links)
            .child(div().flex_1().min_w_0().child(page))
    }

    /// The settings for the account, the playtime, the updates and the preset.
    fn organisation(&self, cx: &mut Context<Self>) -> Div {
        let Some(instance) = self.store.read(cx).instances.get(&self.id) else {
            return div();
        };
        div()
            .children(self.account(instance, cx))
            .child(self.playtime(instance, cx))
            .child(self.channel(instance, cx))
            .children(self.preset(instance, cx))
    }

    /// Makes the action of a setting, where `work` gives what the player chose to core.
    fn change<T: 'static, F>(
        &self,
        work: impl Fn(Forb, InstanceId, T) -> F + Clone + 'static,
    ) -> impl Fn(T, &mut Window, &mut App) + Clone + 'static
    where
        F: Future<Output = ForbResult<()>> + Send + 'static,
    {
        let id = self.id.clone();
        move |choice, _, cx| ui::run_command(cx, |forb| work(forb, id.clone(), choice))
    }

    /// Who plays, if there are several accounts.
    fn account(&self, instance: &Instance, cx: &App) -> Option<Div> {
        let texts = texts(cx);
        let accounts = &self.store.read(cx).accounts.accounts;
        if accounts.len() < 2 {
            return None;
        }
        let account_names = accounts
            .iter()
            .map(|it| (Some(it.id.clone()), (&it.name).into()));
        let names = iter::once((None, texts.instance.default_account.into())).chain(account_names);
        let choose = self.change(|forb, id, account: Option<AccountId>| async move {
            forb.set_account(&id, account.as_ref()).await
        });
        let chosen = instance.account.clone();
        let choices = widgets::choices("account", names, chosen, choose, cx);
        Some(widgets::setting(
            texts.instance.plays_with,
            None,
            choices,
            cx,
        ))
    }

    /// The switch for counting the time played.
    fn playtime(&self, instance: &Instance, cx: &App) -> Div {
        let texts = texts(cx);
        let change =
            self.change(|forb, id, on| async move { forb.set_counts_playtime(&id, on).await });
        let counts = Switch::new("counts-playtime")
            .checked(instance.counts_playtime)
            .accessibility_label(texts.instance.counts_playtime)
            .on_change(move |on: &bool, window, cx| change(*on, window, cx));
        widgets::setting(texts.instance.counts_playtime, None, counts, cx)
    }

    /// Which versions of mods count as updates.
    fn channel(&self, instance: &Instance, cx: &App) -> Div {
        let texts = texts(cx);
        let channels = Channel::ALL.map(|channel| {
            let name = match channel {
                Channel::Same => texts.instance.channel_same,
                Channel::Release => texts.instance.channel_release,
                Channel::Beta => texts.instance.channel_beta,
                Channel::Alpha => texts.instance.channel_alpha,
            };
            (channel, name.into())
        });
        let choose =
            self.change(|forb, id, channel| async move { forb.set_channel(&id, channel).await });
        let channels = widgets::choices("channel", channels, instance.channel, choose, cx);
        widgets::setting(
            texts.instance.channel,
            Some(texts.instance.channel_hint.into()),
            channels,
            cx,
        )
    }

    /// What the instance shares with others, if the player made a preset.
    fn preset(&self, instance: &Instance, cx: &App) -> Option<Div> {
        let texts = texts(cx);
        if self.presets.is_empty() {
            return None;
        }
        let preset_names = self
            .presets
            .iter()
            .map(|it| (Some(it.name.clone()), (&it.name).into()));
        let names = iter::once((None, texts.instance.no_preset.into())).chain(preset_names);
        let choose = self.change(|forb, id, preset: Option<String>| async move {
            forb.set_preset(&id, preset.as_deref()).await
        });
        let chosen = instance.preset.clone();
        let preset = self
            .presets
            .iter()
            .find(|it| Some(&it.name) == chosen.as_ref());
        let instances = &self.store.read(cx).instances.instances;
        let conflict = preset.and_then(|it| texts.preset_conflict(it, instances));
        let hint = conflict.unwrap_or(texts.instance.preset_hint.into());
        let choices = widgets::choices("preset", names, chosen, choose, cx);
        Some(widgets::setting(
            texts.instance.preset,
            Some(hint),
            choices,
            cx,
        ))
    }
}
