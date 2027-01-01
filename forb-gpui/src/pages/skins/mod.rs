//! What an account looks like, with every skin that the player keeps.

mod capes;
mod collection;
mod pose;
mod view;

use std::{
    collections::HashMap,
    f32::consts::{PI, TAU},
    mem,
    sync::Arc,
    time::{Duration, Instant},
};

use forb_core::{AccountId, Back, Daylight, Forb, ForbResult, Looks, Skin, draw_cape, draw_player};
use gpui_kit::{
    component::slider::{SliderEvent, SliderState, ValueMapping},
    *,
};

use crate::{pictures, store::Store, texts::texts, theme::look, ui};
use collection::Saved;
use pose::{MOST_ZOOM, Pose, YAW};

/// How wide and high the picture of the figure is.
const FIGURE: (f32, f32) = (336., 504.);
/// The least time between two pictures of the spinning figure.
const FRAME: Duration = Duration::from_millis(12);
/// The figure doesn't make up for longer breaks.
const LONGEST_FRAME: Duration = Duration::from_millis(50);
/// How slowly and how fast the figure can spin, in turns per minute.
const SPEEDS: (f32, f32) = (1., 30.);
/// How fast it spins at first.
const DEFAULT_SPEED: f32 = 6.;

/// The page with what an account looks like, and the player's collection.
pub(crate) struct SkinsPage {
    store: Entity<Store>,
    account: Option<AccountId>,
    /// What the account wears, or `None` while Forb asks.
    looks: Option<ForbResult<Looks>>,
    /// The bytes of the capes' pictures, by ID.
    capes: HashMap<String, Vec<u8>>,
    /// The sides of the capes that others see, by ID.
    cape_sides: HashMap<String, Arc<RenderImage>>,
    /// The skin that's shown, which the account may not wear yet.
    shown: Option<Skin>,
    /// The ID of the cape that's shown, which the account may not wear yet either.
    cape: Option<String>,
    /// Whether the figure has an elytra instead of the cape, with the same picture.
    has_elytra: bool,
    saved: Vec<Saved>,
    /// The place in `saved` of the skin that the account wears.
    current: Option<usize>,
    /// The place in `saved` of the skin that's shown.
    chosen: Option<usize>,
    /// The window behind the figure, and whether it's dark.
    window: Option<(bool, Arc<RenderImage>)>,
    /// Whether the window that's being drawn is dark.
    draws_window: Option<bool>,
    drawing_window: Task<()>,
    /// How high the page was when it was drawn last.
    height: Pixels,
    pose: Pose,
    /// The `pose` of the newest picture, which may still be in the making.
    drawn: Pose,
    /// Where the figure was in the window when it was drawn last.
    place: Bounds<Pixels>,
    figure: Option<Arc<RenderImage>>,
    /// Where the pointer was when it moved last with the button down.
    dragged: Option<Point<Pixels>>,
    /// `None` spins unless the player wants less motion.
    spins: Option<bool>,
    /// In turns per minute.
    speed: Entity<SliderState>,
    /// Shows the zoom of `pose`, which the wheel changes too.
    zoom: Entity<SliderState>,
    /// The next picture of the figure while it turns.
    spinning: Option<Task<()>>,
    spun_at: Instant,
    /// Whether the account is getting its new looks.
    working: bool,
    _loading: Task<()>,
    _subscriptions: [Subscription; 3],
}

impl SkinsPage {
    /// Creates the page and loads what the account wears.
    pub(crate) fn new(store: &Entity<Store>, cx: &mut Context<Self>) -> Self {
        let zoom = cx.new(|_| {
            SliderState::new()
                .min(1.)
                .max(MOST_ZOOM)
                .step(0.05)
                .mapping(ValueMapping::Logarithmic)
                .default_value(1.)
        });
        let subscriptions = [
            cx.subscribe(&zoom, |this: &mut Self, _, event, cx| {
                if let SliderEvent::Change(value) = event {
                    let times = value.end() / this.pose.zoom;
                    this.pose.zoom(times, (0., 0.));
                    cx.notify();
                }
            }),
            cx.observe(store, |this, store, cx| {
                if store.read(cx).account_to_dress() != this.account.as_ref() {
                    this.load(cx);
                }
                cx.notify();
            }),
            cx.on_release(|this: &mut Self, cx| {
                let saved = this.saved.drain(..).filter_map(|it| it.picture);
                let capes = this.cape_sides.drain().map(|(_, it)| it);
                let window = this.window.take().map(|(_, it)| it);
                let others = [this.figure.take(), window];
                for picture in saved.chain(capes).chain(others.into_iter().flatten()) {
                    cx.drop_image(picture, None);
                }
            }),
        ];
        let speed = cx.new(|_| {
            SliderState::new()
                .min(SPEEDS.0)
                .max(SPEEDS.1)
                .step(1.)
                .default_value(DEFAULT_SPEED)
        });
        let mut page = Self {
            store: store.clone(),
            account: None,
            looks: None,
            capes: HashMap::new(),
            cape_sides: HashMap::new(),
            shown: None,
            cape: None,
            has_elytra: false,
            saved: Vec::new(),
            current: None,
            chosen: None,
            window: None,
            draws_window: None,
            drawing_window: Task::ready(()),
            height: px(0.),
            pose: Pose::START,
            drawn: Pose::START,
            place: Bounds::default(),
            figure: None,
            dragged: None,
            spins: None,
            speed,
            zoom,
            spinning: None,
            spun_at: Instant::now(),
            working: false,
            _loading: Task::ready(()),
            _subscriptions: subscriptions,
        };
        page.load(cx);
        page.load_saved(cx);
        page
    }

    /// Asks Mojang what the account looks like.
    fn load(&mut self, cx: &mut Context<Self>) {
        let store = self.store.read(cx);
        let forb = store.forb.clone();
        self.account = store.account_to_dress().cloned();
        self._loading = Task::ready(());
        self.looks = None;
        self.shown = None;
        self.cape = None;
        self.capes.clear();
        let sides = self.cape_sides.drain().map(|(_, it)| it);
        for old in sides {
            cx.drop_image(old, None);
        }
        self.compare();
        self.draw(cx);
        let Some(account) = self.account.clone() else {
            return;
        };
        let load = async move { load_looks(&forb, &account).await };
        self._loading = ui::run(cx, load, |this, looks, cx| match looks {
            Ok((looks, capes)) => {
                let sides = capes.iter().filter_map(|(id, bytes)| {
                    let side = pictures::drawn(draw_cape(bytes)?)?;
                    Some((id.clone(), side))
                });
                this.cape_sides = sides.collect();
                this.capes = capes;
                this.shown = looks.skin.clone();
                this.looks = Some(Ok(looks));
                this.cape = this.worn_cape();
                this.compare();
                this.draw(cx);
            }
            Err(error) => this.looks = Some(Err(error)),
        });
        cx.notify();
    }

    /// What the account wears, once that's known.
    fn worn(&self) -> Option<&Looks> {
        self.looks.as_ref()?.as_ref().ok()
    }

    /// The ID of the cape that the account wears.
    fn worn_cape(&self) -> Option<String> {
        let worn = self.worn()?.capes.iter().find(|it| it.active);
        worn.map(|it| it.id.clone())
    }

    /// Whether another skin is shown than the account wears.
    fn has_new_skin(&self) -> bool {
        let worn = self.worn().and_then(|it| it.skin.as_ref());
        self.shown.is_some() && self.shown.as_ref() != worn
    }

    /// Whether another cape is chosen than the account wears.
    fn has_new_cape(&self) -> bool {
        self.cape != self.worn_cape()
    }

    /// Looks which of the saved skins are worn and shown.
    fn compare(&mut self) {
        let place = |wanted: Option<&Skin>| {
            let wanted = wanted?;
            let mut saved = self.saved.iter();
            saved.position(|it| it.content.looks_like(wanted))
        };
        let current = place(self.worn().and_then(|it| it.skin.as_ref()));
        let chosen = place(self.shown.as_ref());
        (self.current, self.chosen) = (current, chosen);
    }

    /// Makes a function that draws the figure as it's seen now, so that it can run anywhere.
    fn picture(&self) -> impl FnOnce() -> Option<Arc<RenderImage>> + Send + use<> {
        let cape = self.cape.as_ref().and_then(|it| self.capes.get(it));
        let (skin, cape, camera) = (self.shown.clone(), cape.cloned(), self.pose.camera());
        let has_elytra = self.has_elytra;
        move || {
            let back = if has_elytra {
                Some(Back::Elytra(cape.as_deref()))
            } else {
                cape.as_deref().map(Back::Cape)
            };
            let picture = draw_player(skin.as_ref(), back, camera)?;
            pictures::drawn(picture)
        }
    }

    /// Draws the figure right away as it's seen now.
    fn draw(&mut self, cx: &mut Context<Self>) {
        // It would still show what was there before.
        self.spinning = None;
        self.drawn = self.pose;
        let is_there = self.shown.is_some() || self.worn().is_some();
        let picture = is_there.then(|| self.picture()()).flatten();
        self.replace_figure(picture, cx);
    }

    /// Shows a new picture of the figure, freeing the old one.
    fn replace_figure(&mut self, new: Option<Arc<RenderImage>>, cx: &mut Context<Self>) {
        if let Some(old) = mem::replace(&mut self.figure, new) {
            cx.drop_image(old, None);
        }
        cx.notify();
    }

    /// Whether the figure turns by itself.
    fn spins(&self, cx: &App) -> bool {
        self.spins.unwrap_or(!cx.reduce_motion())
    }

    /// Turns the figure a bit further until the page is drawn again.
    fn spin(&mut self, cx: &mut Context<Self>) {
        let passed = self.spun_at.elapsed().min(LONGEST_FRAME);
        self.spun_at = Instant::now();
        let speed = self.speed.read(cx).value().end() / 60. * TAU;
        self.pose.yaw = (self.pose.yaw + speed * passed.as_secs_f32()) % TAU;
        self.draw_next(cx);
    }

    /// Draws the figure in the background, one picture after the other.
    fn draw_next(&mut self, cx: &mut Context<Self>) {
        self.drawn = self.pose;
        let picture = self.picture();
        let pause = cx.background_executor().timer(FRAME);
        let work = async move {
            let picture = picture();
            pause.await;
            picture
        };
        self.spinning = Some(ui::run(cx, work, |this, picture, cx| {
            this.spinning = None;
            this.replace_figure(picture, cx);
        }));
    }

    /// Shows a skin on the figure without wearing it.
    fn show(&mut self, skin: Skin, cx: &mut Context<Self>) {
        self.shown = Some(skin);
        self.compare();
        self.draw(cx);
    }

    /// Shows what the account wears again.
    fn undo(&mut self, cx: &mut Context<Self>) {
        self.shown = self.worn().and_then(|it| it.skin.clone());
        self.cape = self.worn_cape();
        self.compare();
        self.draw(cx);
    }

    /// Gives the account the skin and the cape that are shown, which can fail on their own.
    fn wear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(account) = self.account.clone() else {
            return;
        };
        let skin = self.has_new_skin().then(|| self.shown.clone()).flatten();
        let cape = self.has_new_cape().then(|| self.cape.clone());
        let forb = self.store.read(cx).forb.clone();
        let (wearer, new_skin, new_cape) = (account.clone(), skin.clone(), cape.clone());
        let work = async move {
            let skin = match new_skin {
                Some(skin) => Some(forb.wear_skin(&account, &skin).await),
                None => None,
            };
            let cape = match new_cape {
                Some(cape) => Some(forb.wear_cape(&account, cape.as_deref()).await),
                None => None,
            };
            (skin, cape)
        };
        self.working = true;
        cx.notify();

        let view = cx.weak_entity();
        ui::run_in(window, cx, work, move |results, _, cx| {
            let skin = skin.filter(|_| matches!(results.0, Some(Ok(()))));
            let cape = cape.filter(|_| matches!(results.1, Some(Ok(()))));
            let texts = texts(cx);
            let text = match (&skin, &cape) {
                (Some(_), Some(_)) => Some(texts.skins.looks_changed),
                (Some(_), None) => Some(texts.skins.skin_changed),
                (None, Some(_)) => Some(texts.skins.cape_changed),
                (None, None) => None,
            };
            if let Some(text) = text {
                ui::say(text, cx);
            }
            let results = [results.0, results.1].into_iter().flatten();
            for error in results.filter_map(Result::err) {
                ui::show_problem(error, cx);
            }
            let _ = view.update(cx, |this, cx| {
                this.working = false;
                if let Some(skin) = &skin {
                    this.store
                        .update(cx, |store, cx| store.show_new_skin(&wearer, skin, cx));
                }
                // The page can be about another account by now.
                if this.account == Some(wearer) {
                    this.has_changed(skin, cape);
                    this.compare();
                }
                cx.notify();
            });
        });
    }

    /// Notes what the account wears now, where `None` is what stayed the same.
    fn has_changed(&mut self, skin: Option<Skin>, cape: Option<Option<String>>) {
        let Some(Ok(looks)) = &mut self.looks else {
            return;
        };
        if skin.is_some() {
            looks.skin = skin;
        }
        if let Some(cape) = cape {
            for it in &mut looks.capes {
                it.active = Some(&it.id) == cape.as_ref();
            }
        }
    }

    /// Makes the figure `times` as big around the pointer, or leaves the page to scroll if it
    /// can't get any bigger or smaller.
    fn zoom(
        &mut self,
        times: f32,
        pointer: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let from_middle = pointer - self.place.center();
        // The picture is smaller in a low window.
        let scale = f32::from(self.place.size.width) / FIGURE.0;
        if scale <= 0. {
            return;
        }
        let place = (
            f32::from(from_middle.x) / scale,
            f32::from(from_middle.y) / scale,
        );
        let before = self.pose;
        self.pose.zoom(times, place);
        if self.pose != before {
            let zoom = self.pose.zoom;
            self.zoom
                .update(cx, |it, cx| it.set_value(zoom, window, cx));
            cx.stop_propagation();
            cx.notify();
        }
    }

    /// The player stopped dragging.
    fn drop_figure(&mut self, cx: &mut Context<Self>) {
        if self.dragged.take().is_some() {
            cx.notify();
        }
    }

    /// Draws the window behind the figure if it isn't there in this light.
    fn draw_window(&mut self, cx: &mut Context<Self>) {
        let is_dark = look(cx).dark;
        if self.window.as_ref().is_some_and(|it| it.0 == is_dark)
            || self.draws_window == Some(is_dark)
        {
            return;
        }
        self.draws_window = Some(is_dark);
        let light = Daylight::of_theme(is_dark);
        let forb = self.store.read(cx).forb.clone();
        let draw = async move { forb.player_window(light).await.map(pictures::drawn) };
        self.drawing_window = ui::run(cx, draw, move |this, picture, cx| match picture {
            Ok(picture) => {
                let new = picture.map(|it| (is_dark, it));
                if let Some((_, old)) = mem::replace(&mut this.window, new) {
                    cx.drop_image(old, None);
                }
            }
            Err(error) => ui::show_problem(error, cx),
        });
    }

    /// Chooses a cape and shows the figure's back.
    fn choose_cape(&mut self, cape: Option<String>, cx: &mut Context<Self>) {
        self.cape = cape;
        self.show_back(self.cape.is_some(), cx);
    }

    /// Shows the cape as an elytra or not.
    fn show_elytra(&mut self, has_elytra: bool, cx: &mut Context<Self>) {
        self.has_elytra = has_elytra;
        self.show_back(has_elytra, cx);
    }

    /// Draws the figure again, from behind if there's `something` new to see.
    fn show_back(&mut self, something: bool, cx: &mut Context<Self>) {
        if something && self.pose.yaw.cos() > 0. {
            self.pose.yaw = YAW + PI;
        }
        self.draw(cx);
    }
}

/// What the account looks like, and the pictures of its capes by their ID.
async fn load_looks(
    forb: &Forb,
    account: &AccountId,
) -> ForbResult<(Looks, HashMap<String, Vec<u8>>)> {
    let looks = forb.looks(account).await?;
    let mut capes = HashMap::new();
    for cape in &looks.capes {
        if let Ok(picture) = forb.fetch_picture(&cape.url).await {
            capes.insert(cape.id.clone(), picture);
        }
    }
    Ok((looks, capes))
}
