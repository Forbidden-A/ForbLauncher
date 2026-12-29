//! Settings, saved a moment after the last change.

use std::{future::Future, io::ErrorKind, path::PathBuf, time::Duration};

use forb_core::{
    Background, Forb, ForbError, ForbResult, GameSettings, InstanceId, OwnTheme, Settings, Theme,
    downloads_folder,
};
use gpui_kit::*;
use tracing::warn;

use super::Store;
use crate::{set_menus, texts, theme, ui};

/// The settings of every instance, or of one.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) enum SettingsOf {
    Everything,
    Instance(InstanceId),
}

/// How long to wait for the next key press before saving.
pub(super) const SAVE_DELAY: Duration = Duration::from_millis(400);

impl Store {
    /// Reads `settings.kdl` again, unless something's about to be saved.
    pub(crate) fn reload_settings(&mut self, cx: &mut Context<Self>) {
        if !self.saves.is_empty() {
            return;
        }

        let forb = self.forb.clone();
        let command = async move { forb.settings().await };
        ui::run(cx, command, |this, loaded, cx| {
            this.use_settings(loaded, cx)
        })
        .detach();
    }

    pub(super) fn use_settings(&mut self, loaded: ForbResult<Settings>, cx: &mut Context<Self>) {
        match loaded {
            Ok(settings) => self.settings = settings,
            Err(error) => self.show_problem(error),
        }
        self.show_appearance(cx);
        self.show_menu_bar(cx);
    }

    pub(crate) fn show_appearance(&mut self, cx: &mut Context<Self>) {
        let own = match theme::shown(&self.settings.appearance, cx) {
            Theme::Own(name) => {
                let name = name.clone();
                self.own_theme(&name)
            }
            _ => None,
        };
        let appearance = &self.settings.appearance;
        let language = appearance.language.unwrap_or_else(texts::system_language);
        let theme = theme::shown(appearance, cx);
        let chosen = appearance.theme.as_ref().unwrap_or(&theme::DEFAULT_THEME);
        let follows_system = *chosen == Theme::System;
        let tint = appearance.background_tint;
        theme::set_text_size(appearance.text_size());
        let less_motion = appearance.less_motion;
        cx.set_reduce_motion(less_motion.unwrap_or_else(theme::system_wants_less_motion));
        theme::show(
            theme,
            own.as_ref(),
            follows_system,
            tint,
            appearance.font.as_deref(),
            cx,
        );
        texts::set_language(language, cx);
        self.draw_changed_windows(cx);
        // The menus are drawn by the system.
        cx.defer(set_menus);
    }

    /// Reads one of the player's own themes, or returns how it was before the mistake that its
    /// file has now.
    fn own_theme(&mut self, name: &str) -> Option<OwnTheme> {
        match self.forb.own_theme(name) {
            Ok(theme) => {
                self.forget_mistake(name);
                self.last_own_theme = Some((name.to_owned(), theme.clone()));
                return Some(theme);
            }
            Err(ForbError::Io(error)) if error.kind() == ErrorKind::NotFound => {
                self.forget_mistake(name);
                return None;
            }
            Err(error) => self.show_mistake(name, error),
        }
        let last = self.last_own_theme.as_ref();
        last.filter(|it| it.0 == name).map(|it| it.1.clone())
    }

    /// Shows a mistake in a theme's file, once.
    fn show_mistake(&mut self, name: &str, error: ForbError) {
        let mistake = Some((name.to_owned(), error.to_string()));
        if self.theme_mistake != mistake {
            self.theme_mistake = mistake;
            self.show_problem(error);
        }
    }

    /// Stops showing the mistake in a theme's file, which is gone.
    fn forget_mistake(&mut self, name: &str) {
        let Some((_, mistake)) = self.theme_mistake.take_if(|it| it.0 == name) else {
            return;
        };
        if self
            .problem
            .as_ref()
            .is_some_and(|it| it.to_string() == mistake)
        {
            self.show_problem(None);
        }
    }

    /// Shows changes of the player's own themes as soon as their files are saved.
    pub(super) fn watch_themes(forb: Forb, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |this, cx| {
            let mut watch = match forb.watch_themes().await {
                Ok(watch) => watch,
                Err(error) => return warn!("can't watch the themes: {error}"),
            };
            loop {
                let names = watch.changed().await;
                let shown = this.update(cx, |this, cx| {
                    for name in names {
                        match this.forb.own_theme(&name) {
                            Err(error @ ForbError::InvalidSettings { .. }) => {
                                this.show_mistake(&name, error);
                            }
                            _ => this.forget_mistake(&name),
                        }
                    }
                    this.theme_changes += 1;
                    this.show_appearance(cx);
                    cx.notify();
                });
                if shown.is_err() {
                    return;
                }
            }
        })
    }

    /// Makes the theme in a file one of the player's own, and shows it with its background.
    pub(crate) fn import_theme(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.act_and(
            cx,
            move |forb| async move { forb.import_theme(&path).await },
            |this, imported, cx| {
                this.theme_changes += 1;
                this.change_settings(cx, |it| {
                    it.appearance.theme = Some(Theme::Own(imported.name));
                    if let Some(picture) = imported.background {
                        it.appearance.background = Some(Background::Picture(picture));
                    }
                });
                cx.notify();
            },
        );
    }

    /// Asks where a theme goes, and writes it there with the background that the player chose.
    pub(crate) fn export_theme(&mut self, name: String, cx: &mut Context<Self>) {
        let folder = downloads_folder().unwrap_or_default();
        let to = cx.prompt_for_new_path(&folder, Some(&Forb::theme_file_name(&name)));
        // A screenshot of a game isn't part of the theme.
        let background = match &self.settings.appearance.background {
            Some(Background::Picture(path)) => Some(path.clone()),
            _ => None,
        };
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(to))) = to.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                let written = to.clone();
                this.act_and(
                    cx,
                    move |forb| async move { forb.export_theme(&name, background, &to).await },
                    move |_, (), cx| {
                        ui::say(texts::texts(cx).exported, cx);
                        cx.reveal_path(&written);
                    },
                );
            });
        })
        .detach();
    }

    /// Uses the changed settings right away, and saves them soon.
    pub(crate) fn change_settings(
        &mut self,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut Settings),
    ) {
        change(&mut self.settings);
        self.show_appearance(cx);
        let game = self.settings.game.clone();
        self.save_soon(SettingsOf::Everything, game, cx);
    }

    /// Changes the other folders with instances, and shows what's in them once that's saved.
    pub(crate) fn change_folders(
        &mut self,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut Vec<PathBuf>),
    ) {
        self.change_settings(cx, |it| change(&mut it.launcher.instance_folders));
        if let Some(save) = self.take_save(&SettingsOf::Everything) {
            Self::run_or_show(cx, save, |this, (), cx| {
                this.draw_windows(cx);
                // The window can have read the old ones when the file dialog closed.
                this.reload_settings(cx);
                this.reload_instances(cx);
            });
        }
    }

    pub(crate) fn change_instance_settings(
        &mut self,
        id: &InstanceId,
        settings: GameSettings,
        cx: &mut Context<Self>,
    ) {
        self.save_soon(SettingsOf::Instance(id.clone()), settings, cx);
    }

    fn save_soon(&mut self, of: SettingsOf, game: GameSettings, cx: &mut Context<Self>) {
        let task = cx.spawn({
            let of = of.clone();
            async move |this, cx| {
                cx.background_executor().timer(SAVE_DELAY).await;
                let _ = this.update(cx, |this, cx| this.save_now(&of, cx));
            }
        });
        self.saves.insert(of, (game, task));
        cx.notify();
    }

    fn save_now(&mut self, of: &SettingsOf, cx: &mut Context<Self>) {
        if let Some(save) = self.take_save(of) {
            // The background is one of the settings.
            Self::run_or_show(cx, save, |this, (), cx| this.draw_windows(cx));
        }
    }

    /// The save that's waiting, to be run right away.
    pub(super) fn take_save(
        &mut self,
        of: &SettingsOf,
    ) -> Option<impl Future<Output = ForbResult<()>> + Send + use<>> {
        let (game, waiting) = self.saves.remove(of)?;
        // It can be the task that called this.
        waiting.detach();

        let (forb, of) = (self.forb.clone(), of.clone());
        let settings = self.settings.clone();
        Some(async move { save(&forb, &of, &settings, &game).await })
    }
}

pub(super) async fn save(
    forb: &Forb,
    of: &SettingsOf,
    settings: &Settings,
    game: &GameSettings,
) -> ForbResult<()> {
    match of {
        SettingsOf::Everything => forb.save_settings(settings).await,
        SettingsOf::Instance(id) => forb.save_instance_settings(id, game).await,
    }
}
