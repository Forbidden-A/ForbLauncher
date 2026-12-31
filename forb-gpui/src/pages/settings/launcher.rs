//! Forb itself: its behaviour, network and folders.

use forb_core::{LauncherSettings, LauncherSwitch, NetworkSettings, TypedNetwork, WhilePlaying};
use gpui_kit::{
    component::{
        Sizable,
        button::Button,
        input::{Input, InputEvent},
        menu::DropdownMenu,
        switch::Switch,
    },
    *,
};

use super::{SettingsPage, change_settings, in_order, looks::MENU};
use crate::{
    store::Store,
    texts::texts,
    ui::{self, Wanted, on_store},
    widgets,
};

impl SettingsPage {
    /// Uses what the player typed about the network, and marks what's wrong.
    pub(super) fn network_changed(&mut self, event: &InputEvent, cx: &mut Context<Self>) {
        if !matches!(event, InputEvent::Change) {
            return;
        }
        let mut network = self.store.read(cx).settings.network.clone();
        self.wrong_network = network.read_typed(TypedNetwork {
            proxy: &ui::text_of(&self.proxy, cx),
            downloads: &ui::text_of(&self.downloads, cx),
            curseforge_key: &ui::text_of(&self.curseforge_key, cx),
            user_agent: &ui::text_of(&self.user_agent, cx),
            microsoft_app: &ui::text_of(&self.microsoft_app, cx),
            discord_app: &ui::text_of(&self.discord_app, cx),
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

    /// Every section about Forb itself.
    pub(super) fn forb_part(&self, cx: &mut Context<Self>) -> Div {
        in_order([
            self.themes(cx),
            self.window_section(cx),
            self.text_section(cx),
            self.home_section(cx),
            self.playing_section(cx),
            self.safety_section(cx),
            self.notification_section(cx),
            self.internet_section(cx),
            self.advanced_section(cx),
        ])
    }

    /// One of the switches, with what it does.
    fn switch(
        &self,
        name: &'static str,
        hint: Option<&'static str>,
        which: LauncherSwitch,
        cx: &App,
    ) -> Div {
        let is_on = self.store.read(cx).settings.launcher.is_on(which);
        let switch = Switch::new(name)
            .checked(is_on)
            .accessibility_label(name)
            .on_change(move |on: &bool, _, cx| {
                change_settings(cx, |it| it.launcher.switch(which, *on));
            });
        widgets::setting(name, hint.map(Into::into), switch, cx)
    }

    /// Backups and the check for malware.
    fn safety_section(&self, cx: &App) -> Div {
        let texts = texts(cx);
        let backups = LauncherSwitch::WorldBackups;
        let rows = [
            self.switch(
                texts.settings.back_up_worlds,
                Some(texts.settings.back_up_worlds_hint),
                backups,
                cx,
            ),
            self.switch(
                texts.settings.malware_check,
                Some(texts.settings.malware_check_hint),
                LauncherSwitch::MalwareCheck,
                cx,
            ),
            self.switch(
                texts.settings.look_for_forb,
                None,
                LauncherSwitch::ForbUpdates,
                cx,
            ),
        ];
        self.sections.section(texts.settings.safety, rows)
    }

    /// What Forb tells the player about.
    fn notification_section(&self, cx: &App) -> Div {
        let texts = texts(cx);
        let rows = [
            self.switch(
                texts.settings.crash_notifications,
                Some(texts.settings.notifications_hint),
                LauncherSwitch::Notifications,
                cx,
            ),
            self.switch(
                texts.settings.ready_notification,
                Some(texts.settings.ready_notification_hint),
                LauncherSwitch::ReadyNotification,
                cx,
            ),
        ];
        self.sections.section(texts.settings.notifications, rows)
    }

    /// What Forb does while a game runs.
    fn playing_section(&self, cx: &App) -> Div {
        let texts = texts(cx);
        let launcher = &self.store.read(cx).settings.launcher;
        let menu_bar = if cfg!(target_os = "macos") {
            texts.settings.menu_bar
        } else {
            texts.settings.tray_icon
        };
        let menu_bar_hint = Some(texts.settings.menu_bar_hint);
        let rows = [
            while_playing(launcher, cx),
            self.switch(menu_bar, menu_bar_hint, LauncherSwitch::MenuBar, cx),
            play_reminder(launcher, cx),
        ];
        self.sections.section(texts.settings.while_playing, rows)
    }

    /// How Forb gets things from the internet.
    fn internet_section(&self, cx: &App) -> Div {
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
                field(Input::new(&self.proxy)),
                cx,
            ),
            widgets::checked_setting(
                texts.settings.downloads_at_once,
                texts.settings.downloads_hint,
                wrong
                    .downloads
                    .then(|| (texts.settings.downloads_wrong)(NetworkSettings::MOST_DOWNLOADS)),
                field(Input::new(&self.downloads)),
                cx,
            ),
            widgets::checked_setting(
                texts.settings.curseforge_key,
                texts.settings.curseforge_key_hint,
                wrong
                    .curseforge_key
                    .then(|| texts.settings.curseforge_key_wrong.into()),
                field(Input::new(&self.curseforge_key).mask_toggle()),
                cx,
            ),
        ];
        self.sections
            .section(texts.settings.internet, rows.into_iter().chain(restart))
    }

    /// What Forb tells others about itself.
    fn advanced_section(&self, cx: &App) -> Div {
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
                &self.user_agent,
            ),
            row(
                texts.settings.microsoft_app,
                texts.settings.microsoft_app_hint,
                wrong.microsoft_app.then_some(texts.settings.app_wrong),
                &self.microsoft_app,
            ),
            row(
                texts.settings.discord_app,
                texts.settings.discord_app_hint,
                wrong.discord_app.then_some(texts.settings.app_wrong),
                &self.discord_app,
            ),
        ];
        self.sections.section(texts.settings.advanced, rows)
    }
}

/// Wide enough for the ID of an app at Microsoft.
const ID: Pixels = px(330.);

/// What Forb does once a game started.
fn while_playing(launcher: &LauncherSettings, cx: &App) -> Div {
    let texts = texts(cx);
    let name = |it: WhilePlaying| match it {
        WhilePlaying::Stay => texts.settings.forb_stays,
        WhilePlaying::Hide => texts.settings.forb_hides,
        WhilePlaying::MenuBar if cfg!(target_os = "macos") => texts.settings.forb_in_menu_bar,
        WhilePlaying::MenuBar => texts.settings.forb_in_tray,
        WhilePlaying::Quit => texts.settings.forb_quits,
    };
    let chosen = launcher.while_playing.unwrap_or_default();
    let hint = match chosen {
        WhilePlaying::Stay | WhilePlaying::Hide => None,
        WhilePlaying::MenuBar => Some(texts.settings.forb_in_menu_bar_hint.into()),
        WhilePlaying::Quit => Some(texts.settings.forb_quits_hint.into()),
    };
    let menu = widgets::dropdown("while-playing", name(chosen), px(190.), cx);
    let menu = menu.dropdown_menu(move |menu, _, _| {
        WhilePlaying::ALL.into_iter().fold(menu, |menu, choice| {
            let choose = move |_: &mut Window, cx: &mut App| {
                change_settings(cx, |settings| {
                    settings.launcher.while_playing = Some(choice)
                });
            };
            menu.item(ui::item(name(choice), choose).checked(choice == chosen))
        })
    });
    widgets::setting(texts.settings.forbs_window, hint, menu, cx)
}

/// After how long Forb suggests a break.
fn play_reminder(launcher: &LauncherSettings, cx: &App) -> Div {
    let texts = texts(cx);
    let chosen = launcher.play_reminder;
    let name = move |minutes: Option<u32>| match minutes {
        Some(minutes) => (texts.settings.hours_short)(minutes / 60),
        None => texts.settings.never.to_owned(),
    };
    let menu = widgets::dropdown("play-reminder", name(chosen), px(120.), cx);
    let menu = menu.dropdown_menu(move |menu, _, _| {
        let choices = [None, Some(60), Some(120), Some(180), Some(240)];
        choices.into_iter().fold(menu, |menu, minutes| {
            let choose = move |_: &mut Window, cx: &mut App| {
                change_settings(cx, |it| it.launcher.play_reminder = minutes);
            };
            menu.item(ui::item(name(minutes), choose).checked(minutes == chosen))
        })
    });
    let hint = Some(texts.settings.play_reminder_hint.into());
    widgets::setting(texts.settings.play_reminder, hint, menu, cx)
}

/// A field at the end of a setting's line.
fn field(input: Input) -> Div {
    let input = input.h(widgets::CONTROL_HEIGHT);
    div().w(MENU).text_left().child(input)
}

/// Other folders with instances.
pub(super) fn folders(launcher: &LauncherSettings, cx: &App) -> Div {
    let texts = texts(cx);
    let add = Button::new("add-folder")
        .small()
        .label(texts.settings.add_folder)
        .on_click(|_, _, cx| {
            Store::global(cx).update(cx, |_, cx| {
                ui::choose(Wanted::Folders, cx, |store, paths, cx| {
                    store.change_folders(cx, |folders| {
                        for path in paths {
                            if !folders.contains(&path) {
                                folders.push(path);
                            }
                        }
                    });
                });
            });
        });
    let folders = launcher
        .instance_folders
        .iter()
        .enumerate()
        .map(|(index, path)| {
            widgets::row(cx)
                .gap(px(8.))
                .child(
                    widgets::note(forb_texts::short_path(path), cx)
                        .flex_1()
                        .min_w_0()
                        .truncate(),
                )
                .child(
                    widgets::close_button(("remove-folder", index), texts.common.remove).on_click(
                        on_store(move |store, cx| {
                            store.change_folders(cx, |folders| {
                                folders.remove(index);
                            });
                        }),
                    ),
                )
        });
    let hint = Some(texts.settings.folders_hint.into());
    div()
        .child(widgets::setting(texts.settings.folders, hint, add, cx))
        .children(folders)
}
