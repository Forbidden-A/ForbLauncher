//! What an account looks like, with every skin that the player keeps.

mod view;

use std::{
    collections::HashMap,
    f32::consts::{PI, TAU},
    fs, mem,
    sync::Arc,
    time::{Duration, Instant},
};

use forb_core::{
    AccountId, Back, Camera, Daylight, Forb, ForbError, ForbResult, Looks, SavedSkin, Skin,
    draw_cape, draw_player,
};
use gpui_kit::{
    component::slider::{SliderEvent, SliderState, ValueMapping},
    *,
};

use crate::{
    pictures,
    store::Store,
    texts::texts,
    theme::look,
    ui::{self, Wanted},
};

/// How many pixels a picture has for each of the window's, for Retina displays.
const SHARPNESS: f32 = 2.;
/// How wide and high the picture of the figure is.
const FIGURE: (f32, f32) = (336., 504.);
/// How big a pixel of the figure's skin is.
const UNIT: f32 = 10.75;
/// The same for a saved skin.
const SMALL: (f32, f32) = (150., 270.);
const SMALL_UNIT: f32 = 6.75;
/// Shows a bit of the side too.
const YAW: f32 = 0.5;
const SMALL_YAW: f32 = 0.35;
/// Looks down a little at the top of the head.
const PITCH: f32 = 0.22;
/// How much bigger the figure can get.
const MOST_ZOOM: f32 = 4.;
/// The least time between two pictures of the spinning figure.
const FRAME: Duration = Duration::from_millis(12);
/// The figure doesn't make up for longer breaks.
const LONGEST_FRAME: Duration = Duration::from_millis(50);
/// In turns per minute.
const SPEEDS: (f32, f32) = (1., 30.);
const DEFAULT_SPEED: f32 = 6.;

/// A skin in the player's collection.
struct Saved {
    skin: SavedSkin,
    /// What's in its file.
    content: Skin,
    picture: Option<Arc<RenderImage>>,
}

/// From where the figure is seen.
#[derive(Clone, Copy, PartialEq)]
struct Pose {
    yaw: f32,
    pitch: f32,
    zoom: f32,
    /// How far the figure is from the middle of its picture, to the right and down.
    shift: (f32, f32),
}

impl Pose {
    const START: Self = Self {
        yaw: YAW,
        pitch: PITCH,
        zoom: 1.,
        shift: (0., 0.),
    };

    /// Turns the figure after the pointer.
    fn turn(&mut self, (right, down): (f32, f32)) {
        /// How far the pointer moves for one radian.
        const WAY: f32 = 80.;

        self.yaw = (self.yaw + right / WAY) % TAU;
        self.pitch = (self.pitch + down / WAY).clamp(-PI / 2., PI / 2.);
    }

    /// Makes the figure `times` as big, where what's at `place` from the middle stays there.
    fn zoom(&mut self, times: f32, place: (f32, f32)) {
        let zoom = (self.zoom * times).clamp(1., MOST_ZOOM);
        let times = zoom / self.zoom;
        let shift = |shift: f32, place: f32, side: f32| {
            let most = side / 2. * (zoom - 1.);
            (place - (place - shift) * times).clamp(-most, most)
        };
        self.shift = (
            shift(self.shift.0, place.0, FIGURE.0),
            shift(self.shift.1, place.1, FIGURE.1),
        );
        self.zoom = zoom;
    }

    /// The camera for the big picture.
    fn camera(&self) -> Camera {
        Camera {
            yaw: self.yaw,
            pitch: self.pitch,
            unit: UNIT * SHARPNESS * self.zoom,
            shift: (self.shift.0 * SHARPNESS, self.shift.1 * SHARPNESS),
            size: sharp(FIGURE),
        }
    }
}

/// How many pixels a picture with this size in the window has.
fn sharp((width, height): (f32, f32)) -> (u32, u32) {
    ((width * SHARPNESS) as u32, (height * SHARPNESS) as u32)
}

/// What an account looks like, and the player's collection.
pub(crate) struct SkinsPage {
    store: Entity<Store>,
    account: Option<AccountId>,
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
    /// The same for the skin that's shown.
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

    /// Loads the collection and draws a picture of each skin.
    fn load_saved(&mut self, cx: &mut Context<Self>) {
        let forb = self.store.read(cx).forb.clone();
        let camera = Camera {
            yaw: SMALL_YAW,
            pitch: PITCH,
            unit: SMALL_UNIT * SHARPNESS,
            shift: (0., 0.),
            size: sharp(SMALL),
        };
        let saved = async move {
            let saved = forb.saved_skins().await.unwrap_or_default().into_iter();
            let saved = saved.filter_map(|skin| {
                let png = fs::read(&skin.path).ok()?;
                let slim = skin.slim;
                let content = Skin { png, slim };
                let picture = draw_player(Some(&content), None, camera);
                Some(Saved {
                    skin,
                    content,
                    picture: picture.and_then(pictures::drawn),
                })
            });
            saved.collect::<Vec<_>>()
        };
        ui::run(cx, saved, |this, saved, cx| {
            let old = mem::replace(&mut this.saved, saved);
            for old in old.into_iter().filter_map(|it| it.picture) {
                cx.drop_image(old, None);
            }
            this.compare();
        })
        .detach();
    }

    /// Draws the figure from the side that it's seen from now.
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

    /// Draws the figure as it's seen now.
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
                (Some(_), Some(_)) => Some(texts.looks_changed),
                (Some(_), None) => Some(texts.skin_changed),
                (None, Some(_)) => Some(texts.cape_changed),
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

    /// Shows a skin that has to be found first.
    fn find<F>(&self, work: impl FnOnce(Forb) -> F, cx: &mut Context<Self>)
    where
        F: Future<Output = ForbResult<Option<Skin>>> + Send + 'static,
    {
        ui::run(
            cx,
            work(self.store.read(cx).forb.clone()),
            |this, found, cx| match found {
                Ok(Some(skin)) => {
                    this.show(skin, cx);
                    this.load_saved(cx);
                }
                Ok(None) => ui::show_problem(ForbError::NoSkin, cx),
                Err(error) => ui::show_problem(error, cx),
            },
        )
        .detach();
    }

    /// Lets the player add a skin from a file.
    fn choose_file(&self, cx: &mut Context<Self>) {
        ui::choose(Wanted::File, cx, |this, mut paths, cx| {
            if let Some(path) = paths.pop() {
                let name = path.file_stem().unwrap_or_default().to_string_lossy();
                // The collection notes slim skins in the name of their file.
                let name = name
                    .trim_end_matches(".slim")
                    .replace(['.', ':', '\\'], " ");
                let read = move |forb: Forb| async move {
                    let skin = forb.read_skin(&path).await?;
                    forb.save_skin(&name, &skin).await?;
                    Ok(Some(skin))
                };
                this.find(read, cx);
            }
        });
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

    /// Asks for a name to keep the shown skin under.
    fn ask_to_save(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(skin) = self.shown.clone() else {
            return;
        };
        let (texts, view) = (texts(cx), cx.weak_entity());
        let save = move |name: String, _: &mut Window, cx: &mut App| {
            let skin = skin.clone();
            let _ = view.update(cx, |this: &mut Self, cx| {
                let forb = this.store.read(cx).forb.clone();
                let work = async move { forb.save_skin(&name, &skin).await };
                ui::run(cx, work, |this, saved, cx| match saved {
                    Ok(()) => this.load_saved(cx),
                    Err(error) => ui::show_problem(error, cx),
                })
                .detach();
            });
        };
        ui::ask_text(texts.keep_skin, None, "", texts.save, save, window, cx);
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
        let light = if is_dark {
            Daylight::Night
        } else {
            Daylight::Day
        };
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

    /// Asks for the new name of a saved skin.
    fn ask_to_rename(&self, skin: SavedSkin, window: &mut Window, cx: &mut Context<Self>) {
        let (texts, view, name) = (texts(cx), cx.weak_entity(), skin.name.clone());
        let rename = move |name: String, _: &mut Window, cx: &mut App| {
            let skin = skin.clone();
            let _ = view.update(cx, |this: &mut Self, cx| {
                let forb = this.store.read(cx).forb.clone();
                let work = async move { forb.rename_skin(&skin, &name).await };
                this.change_saved(work, cx);
            });
        };
        ui::ask_text(texts.rename, None, &name, texts.save, rename, window, cx);
    }

    /// Changes the collection, then reads it again.
    fn change_saved(
        &self,
        work: impl Future<Output = ForbResult<()>> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        ui::run(cx, work, |this, changed, cx| match changed {
            Ok(()) => this.load_saved(cx),
            Err(error) => ui::show_problem(error, cx),
        })
        .detach();
    }

    /// Moves a saved skin to the Trash.
    fn delete(&self, skin: SavedSkin, cx: &mut Context<Self>) {
        let forb = self.store.read(cx).forb.clone();
        self.change_saved(async move { forb.delete_skin(&skin).await }, cx);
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

    /// Asks whose skin to show.
    fn ask_for_player(&self, window: &mut Window, cx: &mut Context<Self>) {
        let (texts, view) = (texts(cx), cx.weak_entity());
        let show = move |name: String, _: &mut Window, cx: &mut App| {
            let _ = view.update(cx, |this: &mut Self, cx| {
                this.find(move |forb| async move { forb.skin_of(&name).await }, cx);
            });
        };
        let hint = Some(texts.player_name_hint.into());
        ui::ask_text(texts.copy_skin, hint, "", texts.show, show, window, cx);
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
