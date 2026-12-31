//! A dialog that moves an instance to another version of Minecraft or mod loader.

use std::time::Duration;

use forb_core::{
    Follows, ForbError, ForbResult, IncludedVersions, InstanceId, Loader, LoaderKind,
    LoaderVersion, Readiness,
};
use gpui_kit::{
    base::IndexPath,
    component::{
        ActiveTheme, Disableable, WindowExt,
        button::{Button, ButtonVariants},
        checkbox::Checkbox,
        select::{Select, SelectEvent, SelectState},
    },
    *,
};

use crate::{
    names::Names,
    store::Store,
    texts::texts,
    theme::{RADIUS, look, text_size},
    ui, widgets,
};

/// How long to wait for another choice before Forb looks at the mods.
const LOOK_DELAY: Duration = Duration::from_millis(400);

/// The dialog with the versions of Minecraft and mod loaders.
struct VersionDialog {
    id: InstanceId,
    version: String,
    loader: Option<LoaderKind>,
    /// `None` takes the best one.
    loader_version: Option<String>,
    versions: Entity<SelectState<Names>>,
    loader_versions: Entity<SelectState<Names>>,
    /// What `loader_versions` lists.
    listed: Option<(LoaderKind, String)>,
    /// The loader and version whose list was wanted last, which isn't loaded again if that failed.
    wanted: Option<(LoaderKind, String)>,
    /// What `versions` lists.
    listed_versions: Vec<SharedString>,
    included: IncludedVersions,
    /// What the player has now.
    current: (String, Option<LoaderKind>),
    /// Whether the worlds are backed up first.
    backs_up: bool,
    /// How many mods are there for the chosen version, or `None` while Forb looks.
    readiness: Option<ForbResult<Readiness>>,
    /// The version and loader that `readiness` is about.
    looked_at: Option<(LoaderKind, String)>,
    _looking: Task<()>,
    _subscriptions: [Subscription; 3],
}

/// Shows the dialog for an instance.
pub(crate) fn show(id: &InstanceId, window: &mut Window, cx: &mut App) {
    let store = Store::global(cx);
    let Some(instance) = store.read(cx).instances.get(id).cloned() else {
        return;
    };
    if store.read(cx).making.versions.is_none() {
        store.update(cx, |store, cx| store.load_versions(cx));
    }

    let id = id.clone();
    let view = cx.new(|cx: &mut Context<VersionDialog>| {
        let select = |cx: &mut Context<VersionDialog>, window: &mut Window| {
            cx.new(|cx| SelectState::new(Names::new(Vec::new()), None, window, cx).searchable(true))
        };
        let (versions, loader_versions) = (select(cx, window), select(cx, window));
        let subscriptions = [
            cx.observe_in(&store, window, |this, _, window, cx| {
                this.fill_lists(window, cx);
                cx.notify();
            }),
            cx.subscribe_in(
                &versions,
                window,
                |this: &mut VersionDialog, _, event: &SelectEvent<Names>, window, cx| {
                    let SelectEvent::Confirm(Some(version)) = event else {
                        return;
                    };
                    this.version = version.to_string();
                    this.loader_version = None;
                    this.wanted = None;
                    this.fill_lists(window, cx);
                    cx.notify();
                },
            ),
            cx.subscribe(
                &loader_versions,
                |this, _, event: &SelectEvent<Names>, _| {
                    let SelectEvent::Confirm(version) = event;
                    this.loader_version = version.as_ref().map(ToString::to_string);
                },
            ),
        ];
        let mut dialog = VersionDialog {
            id,
            version: instance.version_id.clone(),
            loader: instance.loader_kind(),
            loader_version: instance.loader.as_ref().map(|it| it.version.clone()),
            versions,
            loader_versions,
            listed: None,
            wanted: None,
            listed_versions: Vec::new(),
            included: IncludedVersions::default(),
            current: (instance.version_id.clone(), instance.loader_kind()),
            backs_up: true,
            readiness: None,
            looked_at: None,
            _looking: Task::ready(()),
            _subscriptions: subscriptions,
        };
        dialog.fill_lists(window, cx);
        dialog
    });
    ui::show_view(texts(cx).common.change_version, px(460.), view, window, cx);
}

impl VersionDialog {
    /// Looks how many mods are there for the chosen version, if it's another one.
    fn look_at_mods(&mut self, cx: &mut Context<Self>) {
        let is_other = self.current != (self.version.clone(), self.loader);
        let wanted = self
            .loader
            .filter(|_| is_other && self.current.1.is_some())
            .map(|it| (it, self.version.clone()));
        if self.looked_at == wanted {
            return;
        }
        self.looked_at = wanted.clone();
        self.readiness = None;
        let Some((loader, version)) = wanted else {
            self._looking = Task::ready(());
            return;
        };
        let (forb, id) = (Store::forb(cx), self.id.clone());
        let timer = cx.background_executor().timer(LOOK_DELAY);
        let look = async move {
            timer.await;
            forb.readiness(&id, &version, loader).await
        };
        self._looking = ui::run(cx, look, |this, readiness, _| {
            this.readiness = Some(readiness)
        });
    }

    /// How many of the instance's mods have a version that fits.
    fn readiness(&self, cx: &App) -> Option<Div> {
        /// More names would fill the whole dialog.
        const NAMES: usize = 12;

        let texts = texts(cx);
        let (_, version) = self.looked_at.as_ref()?;
        let found = match &self.readiness {
            None => return Some(widgets::note(texts.versions.looking_at_mods, cx)),
            // Changing the version works without it.
            Some(Err(_)) => return None,
            Some(Ok(found)) => found,
        };
        let all = found.count();
        if all == 0 {
            return None;
        }
        let names = |names: &[String]| {
            let rest = names.len().saturating_sub(NAMES);
            let shown = names[..names.len() - rest].join(", ");
            if rest == 0 {
                shown
            } else {
                format!("{shown}, +{rest}")
            }
        };
        let line = |it: String| widgets::paragraph(it, cx).text_size(text_size(12.));
        let quiet = cx.theme().muted_foreground;
        let ready = (texts.versions.mods_ready)(found.ready, all, version);
        let has = |it: &[String]| !it.is_empty();
        Some(
            div()
                .p(px(12.))
                .rounded(RADIUS)
                .bg(look(cx).card)
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(
                    widgets::paragraph(ready, cx)
                        .text_size(text_size(13.))
                        .font_weight(FontWeight::SEMIBOLD),
                )
                .children(
                    has(&found.waiting)
                        .then(|| line((texts.versions.mods_waiting)(&names(&found.waiting)))),
                )
                .children(has(&found.only_test).then(|| {
                    line((texts.versions.mods_only_test)(&names(&found.only_test)))
                        .text_color(quiet)
                }))
                .children(
                    (found.unknown > 0).then(|| {
                        line((texts.versions.mods_unknown)(found.unknown)).text_color(quiet)
                    }),
                ),
        )
    }

    /// Fills both lists with what the store knows, loading what's missing.
    fn fill_lists(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.look_at_mods(cx);
        let store = Store::global(cx);
        if let Some(versions) = &store.read(cx).making.versions {
            let wanted = versions.to_choose(self.included, Some(&self.version));
            let wanted = wanted.into_iter();
            let ids: Vec<SharedString> = wanted.map(|it| (&it.id).into()).collect();
            // Otherwise a search in the list would start again with every change.
            if self.listed_versions != ids {
                self.listed_versions.clone_from(&ids);
                let index = ids.iter().position(|it| *it == self.version);
                self.versions.update(cx, |state, cx| {
                    state.set_items(Names::new(ids), window, cx);
                    state.set_selected_index(index.map(IndexPath::new), window, cx);
                });
            }
        }

        let Some(kind) = self.loader else {
            return;
        };
        let key = (kind, self.version.clone());
        if self.listed.as_ref() == Some(&key) {
            return;
        }
        let known = store.read(cx).making.loader_versions.get(&key).cloned();
        match known {
            None if self.wanted.as_ref() == Some(&key) => {}
            None => {
                self.wanted = Some(key);
                // Not while the store tells about its last change.
                let version = self.version.clone();
                cx.defer(move |cx| {
                    Store::global(cx).update(cx, |store, cx| {
                        store.load_loader_versions(kind, &version, cx);
                    });
                });
            }
            Some(None) => {}
            Some(Some(found)) => {
                let own_version = self.loader_version.as_ref();
                let own = own_version
                    .and_then(|own_version| found.iter().position(|it| it.version == *own_version));
                let index = own.or(LoaderVersion::best(&found));
                let chosen = index.and_then(|it| found.get(it));
                self.loader_version = chosen.map(|it| it.version.clone());
                let names: Vec<SharedString> =
                    found.iter().map(|it| (&it.version).into()).collect();
                self.loader_versions.update(cx, |state, cx| {
                    state.set_items(Names::new(names), window, cx);
                    state.set_selected_index(index.map(IndexPath::new), window, cx);
                });
                self.listed = Some(key);
            }
        }
    }

    /// Changes the version, after a backup of the worlds if the player wants that.
    fn change(&self, window: &mut Window, cx: &mut Context<Self>) {
        let (id, version) = (self.id.clone(), self.version.clone());
        let loader = self.loader.map(|kind| (kind, self.loader_version.clone()));
        let backs_up = self.backs_up;
        window.close_dialog(cx);
        Store::global(cx).update(cx, |store, cx| {
            store.run_file_command(cx, move |forb| async move {
                let loader = match loader {
                    Some((kind, Some(version))) => Some(Loader { kind, version }),
                    Some((kind, None)) => {
                        let best = forb.best_loader(kind, &version).await?;
                        // Without a loader, the mods wouldn't load.
                        Some(best.ok_or_else(|| ForbError::NothingFits(kind.to_string()))?)
                    }
                    None => None,
                };
                if backs_up {
                    forb.back_up_worlds(&id).await?;
                }
                forb.change_version(&id, &version, loader.as_ref()).await
            });
        });
    }

    /// Whether the chosen loader has nothing for the chosen version.
    fn lacks_loader(&self, cx: &App) -> bool {
        let known = &Store::global(cx).read(cx).making.loader_versions;
        let found = self
            .loader
            .and_then(|kind| known.get(&(kind, self.version.clone())));
        matches!(found, Some(Some(found)) if found.is_empty())
    }

    /// The mod loaders, and the versions of the chosen one.
    fn loaders(&self, cx: &mut Context<Self>) -> Div {
        let texts = texts(cx);
        let choose = ui::on_choice(cx, |this: &mut Self, kind, window, cx| {
            this.loader = kind;
            this.loader_version = None;
            this.listed = None;
            this.wanted = None;
            this.fill_lists(window, cx);
        });
        let versions = self.loader.map(|kind| {
            if self.lacks_loader(cx) {
                let text = (texts.common.loader_unavailable)(&kind.to_string(), &self.version);
                return widgets::note(text, cx).into_any_element();
            }
            Select::new(&self.loader_versions)
                .placeholder(texts.common.version)
                .search_placeholder(texts.common.search)
                .into_any_element()
        });
        let kinds = widgets::loaders("dialog-loader", self.loader, choose, cx);
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(widgets::field(texts.common.mod_loader, kinds))
            .children(versions)
    }

    /// Which new versions of Minecraft the instance moves to by itself.
    fn follows(&self, cx: &App) -> Div {
        let texts = texts(cx);
        let ways = [
            (None, texts.versions.follows_nothing.into()),
            (
                Some(Follows::Releases),
                texts.versions.follows_releases.into(),
            ),
            (
                Some(Follows::Snapshots),
                texts.versions.follows_snapshots.into(),
            ),
        ];
        let instance = Store::global(cx).read(cx).instances.get(&self.id);
        let chosen = instance.and_then(|it| it.follows);
        let id = self.id.clone();
        let follow = move |follows, _: &mut Window, cx: &mut App| {
            let id = id.clone();
            ui::run_command(cx, move |forb| async move {
                forb.set_follows(&id, follows).await
            });
        };
        let ways = widgets::choices("follows", ways, chosen, follow, cx);
        widgets::field(texts.versions.follows, ways)
    }
}

impl Render for VersionDialog {
    /// Draws the versions, and what the change means for the mods.
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let texts = texts(cx);
        let include = ui::on_choice(cx, |this: &mut Self, included, window, cx| {
            this.included = included;
            this.fill_lists(window, cx);
        });
        let included = widgets::included_versions(self.included, include, cx);
        let versions = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                Select::new(&self.versions)
                    .placeholder(texts.common.version)
                    .search_placeholder(texts.common.search),
            )
            .child(included);
        let back_up = Checkbox::new("back-up-first")
            .label(texts.versions.back_up_first)
            .checked(self.backs_up)
            .on_change(cx.listener(|this, on: &bool, _, cx| {
                this.backs_up = *on;
                cx.notify();
            }));
        let change = Button::new("change-version")
            .primary()
            .label(texts.common.change_version)
            .disabled(self.lacks_loader(cx))
            .on_click(cx.listener(|this, _, window, cx| this.change(window, cx)));

        div()
            .py(px(8.))
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(widgets::field(texts.common.version, versions))
            .child(self.loaders(cx))
            .children(self.readiness(cx))
            .child(self.follows(cx))
            .child(back_up)
            .child(widgets::hint(texts.versions.change_version_hint, cx))
            .child(widgets::row(cx).justify_end().child(change))
    }
}
