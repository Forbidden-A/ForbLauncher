//! Boxes with what went wrong.

use std::slice;

use forb_core::{AccountId, Blocked, CrashReason, ForbError, Panel, PlayOptions, PlayState};
use gpui_kit::{
    base::LogicalStyledExt,
    component::{Disableable, Sizable, button::Button},
    *,
};

use super::{InstancePage, Large};
use crate::{
    bad_mod,
    full_text::full_text,
    store::{Ended, Store, needs_sign_in},
    texts::texts,
    theme::{look, text_size},
    ui::{self, on_store},
    widgets::{self, NOTICE_STEP},
};

impl InstancePage {
    /// Everything that went wrong, each on a card of its own.
    pub(super) fn notices(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let beside = self.beside_notices(cx);
        let notices = [
            self.start_notice(cx).map(IntoElement::into_any_element),
            self.crash_notice(cx).map(IntoElement::into_any_element),
            self.search_notice(cx).map(IntoElement::into_any_element),
            self.blocked_notice(cx).map(IntoElement::into_any_element),
        ];
        let panel = look(cx).panel;
        let cards = notices.into_iter().flatten().chain(beside).map(|notice| {
            let card = widgets::stepped(panel, NOTICE_STEP).flex_none();
            card.child(notice).into_any_element()
        });
        cards.collect()
    }

    /// Why the game crashed, as far as Forb can tell, and what could help.
    fn crash_notice(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let texts = texts(cx);
        let store = self.store.read(cx);
        let ended = store.failed(&self.id)?;
        let end = ended.as_ref().ok()?;
        let text = texts.crash_of(end);
        let mut buttons = match store.instances.get(&self.id) {
            Some(instance) => bad_mod::remedies(instance, end.crash.as_ref(), texts),
            None => Vec::new(),
        };
        let crash = end.crash.as_ref();
        let has_settings = crash.is_some_and(CrashReason::is_about_settings);
        let mut show = |name: &'static str, label: &'static str, large| {
            let button = Button::new(name).small().label(label).on_click(cx.listener(
                move |this, _, window, cx| {
                    this.open_large(Some(large), window, cx);
                },
            ));
            buttons.push(button);
        };
        if has_settings {
            show(
                "notice-settings",
                texts.instance.instance_options,
                Large::Settings,
            );
        }
        show(
            "notice-log",
            texts.instance.show_log,
            Large::Panel(Panel::Log),
        );
        Some(
            bad_mod::notice(look(cx).coral.opacity(0.14))
                .child(widgets::paragraph(text, cx))
                .child(bad_mod::button_line(buttons, cx)),
        )
    }

    /// Who plays next to the instance's own game, and what went wrong there.
    fn beside_notices(&self, cx: &App) -> Vec<AnyElement> {
        let store = self.store.read(cx);
        let playing = store.playing_beside(&self.id).into_iter().enumerate();
        let playing = playing.map(|(index, account)| self.playing_notice(index, &account, cx));
        let failed = store.failed_beside(&self.id).into_iter().enumerate();
        let failed =
            failed.map(|(index, (account, ended))| self.failed_notice(index, account, ended, cx));
        playing
            .chain(failed)
            .map(IntoElement::into_any_element)
            .collect()
    }

    /// Who plays next to the instance's own game.
    fn playing_notice(&self, index: usize, account: &AccountId, cx: &App) -> Div {
        let texts = texts(cx);
        let store = self.store.read(cx);
        let state = store.state_beside(&self.id, account);
        let mut games = store.games.beside(&self.id);
        let game = games.find(|it| it.beside.as_ref() == Some(account));
        let since = game.and_then(|it| it.started_at);
        let about = match (state, since) {
            (PlayState::Running, Some(since)) => {
                (texts.instance.playing_for)(&(texts.common.duration)(widgets::since(since)))
            }
            _ => widgets::play_action(state, cx).1,
        };
        let instance = store.instances.get(&self.id);
        let folder = instance.map(|it| it.folder_beside(account));
        let folder = folder.filter(|_| since.is_some()).map(|folder| {
            Button::new(("beside-folder", index))
                .small()
                .label(texts.common.open_folder)
                .on_click(move |_, _, cx| cx.open_with_system(&folder))
        });
        let (id, stopped) = (self.id.clone(), account.clone());
        let is_running = state == PlayState::Running;
        let stop = Button::new(("beside-stop", index))
            .small()
            .label(if is_running {
                texts.common.stop
            } else {
                texts.common.cancel
            })
            .disabled(state == PlayState::Quitting)
            .on_click(on_store(move |store, cx| {
                store.stop_beside(&id, &stopped, cx);
            }));
        let accounts = &store.accounts.accounts;
        let found_account = accounts.iter().find(|it| it.id == *account);
        let head = found_account.map(|it| widgets::player_head(it, px(28.), cx));
        widgets::notice(look(cx).selected)
            .flex_row_dir(cx)
            .items_center()
            .children(head)
            .child(widgets::two_lines(
                store.name_of(account).to_owned(),
                about,
                cx,
            ))
            .children(folder)
            .child(stop)
    }

    /// Why the game of another account ended.
    fn failed_notice(&self, index: usize, account: &AccountId, ended: &Ended, cx: &App) -> Div {
        let texts = texts(cx);
        let store = self.store.read(cx);
        let text = match ended {
            Err(error) => texts.error(error),
            Ok(end) => texts.crash_of(end),
        };
        let button = |name: &'static str, label| Button::new((name, index)).small().label(label);
        let start = |anyway| {
            let (id, account) = (self.id.clone(), account.clone());
            on_store(move |store: &mut Store, cx: &mut Context<Store>| {
                store.play_beside(&id, &account, anyway, cx);
            })
        };
        let error = ended.as_ref().err();
        let sign_in = error.is_some_and(needs_sign_in).then(|| {
            button("beside-sign-in", texts.common.sign_in).on_click(on_store(Store::go_to_sign_in))
        });
        let again = error
            .is_some_and(ForbError::is_worth_a_retry)
            .then(|| button("beside-again", texts.common.try_again).on_click(start(false)));
        let anyway = error
            .is_some_and(ForbError::can_be_ignored)
            .then(|| button("beside-anyway", texts.instance.start_anyway).on_click(start(true)));
        let instance = store.instances.get(&self.id);
        let folder = instance.map(|it| it.folder_beside(account));
        let log = folder.map(|folder| folder.join("logs/latest.log"));
        let log_file = log.filter(|log| error.is_none() && log.is_file());
        let log = log_file.map(|log_file| {
            button("beside-log", texts.instance.show_log)
                .on_click(move |_, _, cx| ui::open_text(log_file.clone(), cx))
        });
        let (id, forgotten) = (self.id.clone(), account.clone());
        let dismiss = button("beside-dismiss", texts.instance.dismiss).on_click(on_store(
            move |store, cx| {
                store.forget_beside(&id, &forgotten);
                cx.notify();
            },
        ));
        let buttons = [sign_in, again, anyway, log, Some(dismiss)];
        bad_mod::notice(look(cx).coral.opacity(0.14))
            .child(widgets::subtitle(store.name_of(account).to_owned()))
            .child(widgets::paragraph(text, cx))
            .child(bad_mod::button_line(buttons.into_iter().flatten(), cx))
    }

    /// How far the search for a bad mod is.
    fn search_notice(&self, cx: &App) -> Option<impl IntoElement + use<>> {
        bad_mod::search_notice(self.store.read(cx).instances.get(&self.id)?, cx)
    }

    /// Why the last game didn't start.
    fn start_notice(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let texts = texts(cx);
        let ended = self.store.read(cx).ended(&self.id)?;
        let error = ended.as_ref().err()?;
        let text = texts.error(error);
        let id = self.id.clone();
        let anyway = Button::new("start-anyway")
            .small()
            .label(texts.instance.start_anyway)
            .on_click(on_store(move |store, cx| {
                let options = PlayOptions {
                    anyway: true,
                    ..PlayOptions::default()
                };
                store.play_with(&id, options, cx);
            }));
        let id = self.id.clone();
        let again = error.is_worth_a_retry().then(|| {
            Button::new("start-again")
                .small()
                .label(texts.common.try_again)
                .on_click(on_store(move |store, cx| store.play(&id, cx)))
        });
        let sign_in = needs_sign_in(error).then(|| {
            Button::new("notice-sign-in")
                .small()
                .label(texts.common.sign_in)
                .on_click(on_store(Store::go_to_sign_in))
        });
        let malware = match error {
            ForbError::Malware { file, report, .. } => Some(self.malware_buttons(file, report, cx)),
            _ => None,
        };

        Some(
            widgets::notice(look(cx).coral.opacity(0.14))
                .flex_row_dir(cx)
                .items_center()
                .child(div().flex_1().min_w_0().child(widgets::paragraph(text, cx)))
                .children(malware)
                .children(sign_in)
                .children(again)
                .children(error.can_be_ignored().then_some(anyway)),
        )
    }

    /// The buttons for a mod that contains malware, which open the report or remove the mod.
    fn malware_buttons(&self, file: &str, report: &str, cx: &App) -> Div {
        let texts = texts(cx);
        let (file, report) = (file.to_owned(), report.to_owned());
        let id = self.id.clone();
        let read = Button::new("read-report")
            .small()
            .label(texts.instance.read_report)
            .on_click(move |_, _, cx| cx.open_url(&report));
        let remove = Button::new("remove-malware")
            .small()
            .label(texts.common.move_to_trash)
            .on_click(move |_, window, cx| {
                let (id, path) = (id.clone(), format!("mods/{file}"));
                let work = move |_: &mut Window, cx: &mut App| {
                    let path = path.clone();
                    Store::global(cx).update(cx, |store, cx| {
                        store.run_fix(&id, cx, |forb, id| async move {
                            forb.remove_file(&id, &path).await
                        });
                    });
                };
                ui::ask_to_trash(slice::from_ref(&file), work, window, cx);
            });
        widgets::row(cx)
            .flex_none()
            .gap(px(8.))
            .child(read)
            .child(remove)
    }

    /// Asks about the first thing that the sandbox blocked and nobody decided about.
    fn blocked_notice(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let texts = texts(cx);
        let blocked = self.blocked.iter().find(|it| !it.dismissed)?;
        let running = self.store.read(cx).play_state(&self.id) == PlayState::Running;
        let hint = running && !blocked.off_limits;
        let undo = (!blocked.off_limits).then_some(texts.instance.allow_hint);
        let path = blocked.path.clone();
        let dismiss = Button::new("dismiss-blocked")
            .small()
            .label(texts.instance.dismiss)
            .on_click(cx.listener(move |this, _, _, cx| {
                let (id, path) = (this.id.clone(), path.clone());
                this.store
                    .update(cx, |store, cx| store.dismiss_blocked(&id, path, cx));
            }));

        Some(
            widgets::notice(look(cx).selected)
                .flex_row_dir(cx)
                .items_center()
                .child(
                    self.blocked_text(blocked, cx)
                        .children(undo.map(|it| widgets::hint(it, cx)))
                        .children(hint.then(|| widgets::note(texts.common.mods_next_start, cx))),
                )
                .children((!blocked.off_limits).then(|| self.allow_button("allow", blocked, cx)))
                .child(dismiss),
        )
    }

    /// The path, and who wanted what there.
    fn blocked_text(&self, blocked: &Blocked, cx: &App) -> Div {
        let texts = texts(cx);
        let what = (texts.instance.blocked)(blocked.suspect.as_deref(), blocked.write);
        let forever = blocked.off_limits.then_some(texts.instance.blocked_forever);
        let path = forb_texts::short_path(&blocked.path);
        div()
            .flex_1()
            .min_w_0()
            .child(
                div()
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(full_text(path)),
            )
            .child(widgets::paragraph(what, cx).text_size(text_size(12.)))
            .children(forever.map(|it| widgets::paragraph(it, cx).text_size(text_size(12.))))
    }

    /// The button that opens a blocked folder to the game.
    fn allow_button(
        &self,
        id: impl Into<ElementId>,
        blocked: &Blocked,
        cx: &mut Context<Self>,
    ) -> Button {
        let path = blocked.path.clone();
        Button::new(id)
            .small()
            .label(texts(cx).instance.allow)
            .on_click(cx.listener(move |this, _, _, cx| {
                let (id, path) = (this.id.clone(), path.clone());
                this.store
                    .update(cx, |store, cx| store.allow_blocked(&id, path, cx));
            }))
    }

    /// What the player didn't allow, in case they change their mind.
    pub(super) fn dismissed(&self, cx: &mut Context<Self>) -> Option<Div> {
        let dismissed: Vec<_> = self.blocked.iter().filter(|it| it.dismissed).collect();
        if dismissed.is_empty() {
            return None;
        }

        let rows: Vec<_> = dismissed
            .into_iter()
            .enumerate()
            .map(|(index, blocked)| {
                let allow =
                    (!blocked.off_limits).then(|| self.allow_button(("allow", index), blocked, cx));
                widgets::row(cx)
                    .gap(px(12.))
                    .py(px(8.))
                    .child(self.blocked_text(blocked, cx))
                    .children(allow)
            })
            .collect();
        let title = widgets::subtitle(texts(cx).instance.blocked_before).pt(px(20.));
        Some(div().child(title).children(rows))
    }
}
