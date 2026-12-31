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
            self.notice(cx).map(IntoElement::into_any_element),
            self.crash_notice(cx).map(IntoElement::into_any_element),
            self.search_notice(cx).map(IntoElement::into_any_element),
            self.blocked_notice(cx).map(IntoElement::into_any_element),
        ];
        let panel = look(cx).panel;
        let cards = notices.into_iter().flatten().chain(beside).map(|it| {
            let card = widgets::stepped(panel, NOTICE_STEP).flex_none();
            card.child(it).into_any_element()
        });
        cards.collect()
    }

    /// Why the game crashed, as far as Forb can tell, and what could help.
    pub(super) fn crash_notice(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let texts = texts(cx);
        let store = self.store.read(cx);
        let ended = store.failed(&self.id)?;
        let end = ended.as_ref().ok()?;
        let text = match (&end.crash, end.exit_code) {
            (Some(reason), _) => texts.crash(reason),
            (None, Some(code)) => (texts.crashed)(code),
            (None, None) => texts.killed.into(),
        };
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
            show("notice-settings", texts.instance_options, Large::Settings);
        }
        show("notice-log", texts.show_log, Large::Panel(Panel::Log));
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
        let since = games.find(|it| it.beside.as_ref() == Some(account));
        let since = since.and_then(|it| it.started_at);
        let about = match (state, since) {
            (PlayState::Running, Some(since)) => {
                (texts.playing_for)(&(texts.duration)(widgets::since(since)))
            }
            _ => widgets::play_action(state, cx).1,
        };
        let folder = store.instances.get(&self.id);
        let folder = folder.map(|it| it.folder_beside(account));
        let folder = folder.filter(|_| since.is_some()).map(|folder| {
            Button::new(("beside-folder", index))
                .small()
                .label(texts.open_folder)
                .on_click(move |_, _, cx| cx.open_with_system(&folder))
        });
        let (id, stopped) = (self.id.clone(), account.clone());
        let is_running = state == PlayState::Running;
        let stop = Button::new(("beside-stop", index))
            .small()
            .label(if is_running { texts.stop } else { texts.cancel })
            .disabled(state == PlayState::Quitting)
            .on_click(on_store(move |store, cx| {
                store.stop_beside(&id, &stopped, cx);
            }));
        let accounts = &store.accounts.accounts;
        let head = accounts.iter().find(|it| it.id == *account);
        let head = head.map(|it| widgets::player_head(it, px(28.), cx));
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
            Ok(end) => match (&end.crash, end.exit_code) {
                (Some(reason), _) => texts.crash(reason),
                (None, Some(code)) => (texts.crashed)(code),
                (None, None) => texts.killed.into(),
            },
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
            button("beside-sign-in", texts.sign_in).on_click(on_store(Store::go_to_sign_in))
        });
        let again = error
            .is_some_and(ForbError::is_worth_a_retry)
            .then(|| button("beside-again", texts.try_again).on_click(start(false)));
        let anyway = error
            .is_some_and(ForbError::can_be_ignored)
            .then(|| button("beside-anyway", texts.start_anyway).on_click(start(true)));
        let folder = store.instances.get(&self.id);
        let folder = folder.map(|it| it.folder_beside(account));
        let log = folder.map(|folder| folder.join("logs/latest.log"));
        let log = log.filter(|log| error.is_none() && log.is_file());
        let log = log.map(|log| {
            button("beside-log", texts.show_log)
                .on_click(move |_, _, cx| ui::open_text(log.clone(), cx))
        });
        let (id, forgotten) = (self.id.clone(), account.clone());
        let dismiss =
            button("beside-dismiss", texts.dismiss).on_click(on_store(move |store, cx| {
                store.forget_beside(&id, &forgotten);
                cx.notify();
            }));
        let buttons = [sign_in, again, anyway, log, Some(dismiss)];
        bad_mod::notice(look(cx).coral.opacity(0.14))
            .child(widgets::subtitle(store.name_of(account).to_owned()))
            .child(widgets::paragraph(text, cx))
            .child(bad_mod::button_line(buttons.into_iter().flatten(), cx))
    }

    /// How far the search for a bad mod is.
    pub(super) fn search_notice(&self, cx: &App) -> Option<impl IntoElement + use<>> {
        bad_mod::search_notice(self.store.read(cx).instances.get(&self.id)?, cx)
    }

    /// Why the last game didn't start.
    pub(super) fn notice(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let texts = texts(cx);
        let ended = self.store.read(cx).ended(&self.id)?;
        let error = ended.as_ref().err()?;
        let text = texts.error(error);
        let id = self.id.clone();
        let anyway = Button::new("start-anyway")
            .small()
            .label(texts.start_anyway)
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
                .label(texts.try_again)
                .on_click(on_store(move |store, cx| store.play(&id, cx)))
        });
        let sign_in = needs_sign_in(error).then(|| {
            Button::new("notice-sign-in")
                .small()
                .label(texts.sign_in)
                .on_click(on_store(Store::go_to_sign_in))
        });
        let malware = match error {
            ForbError::Malware { file, report, .. } => Some((file.clone(), report.clone())),
            _ => None,
        };
        let malware = malware.map(|(file, report)| {
            let id = self.id.clone();
            let read = Button::new("read-report")
                .small()
                .label(texts.read_report)
                .on_click(move |_, _, cx| cx.open_url(&report));
            let remove = Button::new("remove-malware")
                .small()
                .label(texts.move_to_trash)
                .on_click(move |_, window, cx| {
                    let (id, path) = (id.clone(), format!("mods/{file}"));
                    let work = move |_: &mut Window, cx: &mut App| {
                        let (removed, path) = (id.clone(), path.clone());
                        Store::global(cx).update(cx, |store, cx| {
                            store.forget_end(&id);
                            store.run_file_command(cx, move |forb| async move {
                                forb.remove_file(&removed, &path).await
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
        });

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

    /// Asks about the first thing that the sandbox blocked and nobody decided about.
    pub(super) fn blocked_notice(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let texts = texts(cx);
        let blocked = self.blocked.iter().find(|it| !it.dismissed)?;
        let running = self.store.read(cx).play_state(&self.id) == PlayState::Running;
        let hint = running && !blocked.off_limits;
        let undo = (!blocked.off_limits).then_some(texts.allow_hint);
        let path = blocked.path.clone();
        let dismiss = Button::new("dismiss-blocked")
            .small()
            .label(texts.dismiss)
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
                        .children(hint.then(|| widgets::note(texts.mods_next_start, cx))),
                )
                .children((!blocked.off_limits).then(|| self.allow_button("allow", blocked, cx)))
                .child(dismiss),
        )
    }

    /// The path, and who wanted what there.
    fn blocked_text(&self, blocked: &Blocked, cx: &App) -> Div {
        let texts = texts(cx);
        let what = (texts.blocked)(blocked.suspect.as_deref(), blocked.write);
        let forever = blocked.off_limits.then_some(texts.blocked_forever);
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
            .label(texts(cx).allow)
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
        let title = widgets::subtitle(texts(cx).blocked_before).pt(px(20.));
        Some(div().child(title).children(rows))
    }
}
