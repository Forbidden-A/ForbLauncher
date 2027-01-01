//! The last places, and what's running or can be updated.

use std::sync::Arc;

use forb_core::{Game, Instance, LastPlace, PlayState, StartIn};
use gpui_kit::{component::button::Button, *};

use super::HomePage;
use crate::{
    icons,
    pages::{
        instance::session,
        playtime::{DAYS, chart},
    },
    pictures,
    store::{Page, Store},
    texts::texts,
    theme::{RADIUS, look},
    ui::{self, on_store},
    widgets,
};

/// How many places the player can go back to.
pub(super) const PLACES: usize = 5;
/// How many instances with updates have a row.
const SHOWN_UPDATES: usize = 3;
/// How high the chart of the last days is.
const CHART: f32 = 60.;
/// How wide and high the picture of a row is.
const PICTURE: Pixels = px(38.);
/// How many pixels the picture of a world or server has.
const PICTURE_SIZE: (u32, u32) = (96, 96);

/// The picture of a world or server, blocking.
pub(super) fn picture(place: &LastPlace) -> Option<Arc<RenderImage>> {
    match (&place.picture, &place.icon) {
        (Some(path), _) => pictures::small_file(path, PICTURE_SIZE),
        (None, Some(icon)) => pictures::small_base64(icon, PICTURE_SIZE),
        (None, None) => None,
    }
}

impl HomePage {
    /// Everything next to the cards.
    pub(super) fn side(&self, store: &Store, cx: &App) -> Div {
        let games = store
            .games
            .games
            .iter()
            .filter(|it| it.started_at.is_some());
        let mut running: Vec<_> = games
            .filter_map(|it| Some((store.instances.get(&it.instance_id)?, it)))
            .collect();
        running.sort_by_key(|(instance, _)| instance.name.to_lowercase());
        let below = if running.is_empty() {
            updates(store, cx)
        } else {
            Some(self.running(&running, store, cx))
        };
        div()
            .flex()
            .flex_col()
            .gap(widgets::GAP)
            .child(self.jump_back_in(store, cx))
            .children(below)
            .children(last_days(store, cx))
    }

    /// The worlds and servers where the player was last.
    fn jump_back_in(&self, store: &Store, cx: &App) -> Div {
        let texts = texts(cx);
        let places = self.places.iter().enumerate();
        let rows: Vec<_> = places
            .filter_map(|(index, place)| {
                let instance = store.instances.get(&place.instance)?;
                Some(self.place(index, place, instance, store, cx))
            })
            .collect();
        let empty = rows
            .is_empty()
            .then(|| widgets::hint(texts.home.nothing_played, cx).pt(px(4.)));
        side_card(widgets::heading(16., texts.home.jump_back_in), cx)
            .children(empty)
            .children(rows)
    }

    /// One world or server, with a button that starts there.
    fn place(
        &self,
        index: usize,
        place: &LastPlace,
        instance: &Instance,
        store: &Store,
        cx: &App,
    ) -> Div {
        let texts = texts(cx);
        let about = match place.place {
            StartIn::World(_) => (texts.home.world_in)(&instance.name),
            StartIn::Server(_) => (texts.home.server_in)(&instance.name),
        };
        let picture = match self.pictures.get(&index) {
            Some(picture) => div()
                .flex_none()
                .size(PICTURE)
                .child(img(picture.clone()).size_full().rounded(RADIUS)),
            None => widgets::instance_tile(instance, PICTURE, cx),
        };
        let (id, start_in) = (place.instance.clone(), place.place.clone());
        let is_ready = store.play_state(&id) == PlayState::Ready;
        let play = widgets::icon_button(
            ("play-place", index),
            icons::play(),
            format!("{}: {}", texts.common.play, place.name),
            px(30.),
        )
        .on_click(on_store(move |store, cx| {
            store.play_in(&id, start_in.clone(), cx);
        }));
        widgets::list_row(cx)
            .child(picture)
            .child(widgets::two_lines(place.name.clone(), about, cx))
            .child(gpui_kit::component::Disableable::disabled(play, !is_ready))
    }

    /// The running games, with a button that stops each.
    fn running(&self, running: &[(&Instance, &Game)], store: &Store, cx: &App) -> Div {
        let texts = texts(cx);
        let rows = running.iter().enumerate().map(|(index, (instance, game))| {
            let since = game.started_at;
            let since = since
                .map(|it| (texts.home.running_for)(&(texts.common.duration)(widgets::since(it))));
            let player = game.beside.as_ref().map(|it| store.name_of(it).to_owned());
            let about: Vec<_> = player.into_iter().chain(since).collect();
            let (id, beside) = (instance.id.clone(), game.beside.clone());
            let stop = Button::new(("stop-running", index))
                .h(px(32.))
                .px(px(12.))
                .border_0()
                .font_weight(FontWeight::SEMIBOLD)
                .label(texts.common.stop)
                .on_click(on_store(move |store, cx| match &beside {
                    Some(account) => store.stop_beside(&id, account, cx),
                    None => store.stop(&id, cx),
                }));
            let row = widgets::list_row(cx)
                .child(widgets::instance_tile(instance, PICTURE, cx))
                .child(widgets::two_lines(
                    instance.name.clone(),
                    about.join(" · "),
                    cx,
                ))
                .child(stop);
            let session = store.forb.session(&instance.id);
            let session = session.filter(|_| game.beside.is_none());
            let session =
                session.map(|it| div().pb(px(12.)).child(session::numbers(&it, true, cx)));
            div().child(row).children(session)
        });
        side_card(widgets::heading(16., texts.home.running), cx).children(rows)
    }
}

/// The instances with updates and how many each has, or `None` without any.
fn updates(store: &Store, cx: &App) -> Option<Div> {
    let texts = texts(cx);
    let found: Vec<_> = store
        .sorted()
        .into_iter()
        .filter_map(|it| Some((it, store.found_updates(&it.id)?.updates.len())))
        .filter(|(_, count)| *count > 0)
        .collect();
    if found.is_empty() {
        return None;
    }
    let count = found.iter().map(|it| it.1).sum();
    let title = widgets::row(cx)
        .gap(px(8.))
        .child(widgets::heading(16., texts.common.all_updates))
        .child(widgets::note(
            (texts.home.updates_in)(count, found.len()),
            cx,
        ));
    let first_found = found.iter().take(SHOWN_UPDATES).enumerate();
    let rows = first_found.map(|(index, (instance, count))| {
        widgets::list_row(cx)
            .id(("instance-updates", index))
            .cursor_pointer()
            .on_click(ui::open(Page::Instance(instance.id.clone())))
            .child(widgets::instance_tile(instance, PICTURE, cx))
            .child(widgets::two_lines(
                instance.name.clone(),
                (texts.common.updates)(*count),
                cx,
            ))
    });
    let show = Button::new("show-updates")
        .h(px(32.))
        .px(px(12.))
        .border_0()
        .font_weight(FontWeight::SEMIBOLD)
        .label(texts.home.show_updates)
        .on_click(ui::open(Page::Updates));
    Some(
        side_card(title, cx).children(rows).child(
            widgets::row(cx)
                .pt(px(14.))
                .border_t_1()
                .border_color(look(cx).hairline)
                .child(show),
        ),
    )
}

/// The chart of the time played lately, once there's something to see.
fn last_days(store: &Store, cx: &App) -> Option<Div> {
    let days = store.forb.playtime_by_day(DAYS);
    let has_days = days.iter().any(|it| widgets::worth_time(it.1).is_some());
    (has_days && store.settings.appearance.shows_playtime()).then(|| {
        let chart = chart(&days, CHART, cx);
        widgets::card(cx)
            .px(px(16.))
            .pt(px(14.))
            .pb(px(16.))
            .child(chart)
    })
}

/// A card with a title.
fn side_card(title: Div, cx: &App) -> Div {
    widgets::card(cx)
        .px(px(16.))
        .pt(px(14.))
        .pb(px(16.))
        .child(title.pb(px(10.)))
}
