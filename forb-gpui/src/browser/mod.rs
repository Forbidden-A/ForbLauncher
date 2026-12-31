//! The browser for projects on Modrinth and CurseForge.

mod details;
mod search;

use std::{collections::HashMap, sync::Arc, time::Duration};

use forb_core::{
    Category, ForbError, ForbResult, Instance, InstanceId, LoaderKind, Platform, Project,
    ProjectKind, ProjectSort, ProjectVersion, Update, collection_id,
};
use gpui_kit::{
    component::{
        input::{InputEvent, InputState},
        select::{SelectEvent, SelectState},
    },
    *,
};

use crate::{
    collection,
    names::Names,
    store::{InstallKey, Store},
    texts::texts,
    ui, widgets,
};
use details::{Details, Versions};
use search::SEARCH_DELAY;

/// How wide and high an icon is.
const ICON_SIDE: Pixels = px(44.);
/// How many pixels an icon has, enough to be sharp on a Retina display.
const ICON_SIZE: (u32, u32) = (96, 96);

/// Finds mods and more for an instance, or modpacks that become new ones.
pub(crate) struct Browser {
    store: Entity<Store>,
    /// The instance that gets what's installed, or `None` for modpacks.
    instance: Option<InstanceId>,
    platform: Platform,
    kind: ProjectKind,
    sort: ProjectSort,
    /// What the platform has for `kind`.
    categories: Vec<Category>,
    /// The version of Minecraft and the mod loader that modpacks should be for.
    wanted: (Option<String>, Option<LoaderKind>),
    /// By their IDs.
    chosen_categories: Vec<String>,
    text: Entity<InputState>,
    projects: Vec<Project>,
    /// How many projects to skip to find more.
    next: Option<usize>,
    /// Why the last search failed.
    problem: Option<ForbError>,
    searching: Option<Task<()>>,
    /// By address.
    icons: HashMap<String, Arc<RenderImage>>,
    loading_icons: Vec<Task<()>>,
    details: Option<Details>,
    /// Where the player is in the results.
    scroll: ScrollHandle,
    _subscriptions: [Subscription; 4],
}

impl Browser {
    /// A browser for `instance`, or for modpacks without one.
    pub(crate) fn new(
        store: &Entity<Store>,
        instance: Option<InstanceId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = texts(cx).common.search;
        let text = cx.new(|cx| InputState::new(window, cx).placeholder(search));
        ui::focus(&text, window, cx);
        let subscriptions = [
            cx.observe(store, |this, store, cx| {
                this.look_for_key(&store, cx);
                cx.notify();
            }),
            cx.subscribe_in(&text, window, |this, text, event, window, cx| match event {
                InputEvent::Change => {
                    let value = text.read(cx).value();
                    if let Some(id) = &this.instance
                        && collection_id(&value).is_some()
                    {
                        collection::show(id.clone(), value.to_string(), window, cx);
                        text.update(cx, |text, cx| text.set_value("", window, cx));
                        this.search(0, Duration::ZERO, cx);
                        return;
                    }
                    this.search(0, SEARCH_DELAY, cx);
                }
                InputEvent::PressEnter { .. } => this.search(0, Duration::ZERO, cx),
                _ => {}
            }),
            cx.observe_window_activation(window, |this, window, cx| {
                if window.is_window_active() {
                    this.look_at_instance(cx);
                }
            }),
            cx.on_release(|this, cx| this.forget_icons(cx)),
        ];

        let kind = {
            let store = store.read(cx);
            let instance = instance.as_ref().and_then(|id| store.instances.get(id));
            ProjectKind::all_for(instance)[0]
        };
        let mut browser = Self {
            store: store.clone(),
            instance,
            platform: Platform::Modrinth,
            kind,
            sort: ProjectSort::default(),
            categories: Vec::new(),
            wanted: (None, None),
            chosen_categories: Vec::new(),
            text,
            projects: Vec::new(),
            next: None,
            problem: None,
            searching: None,
            icons: HashMap::new(),
            loading_icons: Vec::new(),
            details: None,
            scroll: ScrollHandle::new(),
            _subscriptions: subscriptions,
        };
        browser.look_at_instance(cx);
        browser.load_categories(cx);
        browser.search(0, Duration::ZERO, cx);
        browser
    }

    /// Shows projects of `kind`, ready to type what to search for.
    pub(crate) fn show_kind(
        &mut self,
        kind: ProjectKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        ui::focus(&self.text, window, cx);
        if self.kind != kind {
            self.kind = kind;
            self.details = None;
            self.load_categories(cx);
            self.search(0, Duration::ZERO, cx);
        }
    }

    /// Searches again once there's the key that was missing.
    fn look_for_key(&mut self, store: &Entity<Store>, cx: &mut Context<Self>) {
        let is_missing = matches!(self.problem, Some(ForbError::NoCurseForgeKey));
        if is_missing && store.read(cx).forb.has_curseforge_key() {
            self.load_categories(cx);
            self.search(0, Duration::ZERO, cx);
        }
    }

    /// Lets the player type what to search for.
    pub(crate) fn find(&self, window: &mut Window, cx: &mut Context<Self>) {
        ui::focus(&self.text, window, cx);
    }

    /// Reads what's already in the instance, and searches for updates if that was long ago.
    fn look_at_instance(&self, cx: &mut Context<Self>) {
        if let Some(id) = &self.instance {
            self.store.update(cx, |store, cx| {
                store.reload_installed(id, cx);
                store.search_updates_if_old(id, cx);
            });
        }
    }

    /// Forgets every icon, and stops loading more.
    fn forget_icons(&mut self, cx: &mut App) {
        self.loading_icons.clear();
        for (_, icon) in self.icons.drain() {
            cx.drop_image(icon, None);
        }
    }

    /// Opens the details of `project`, or closes them again.
    fn toggle(&mut self, project: &Project, window: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        if self.is_open(project) {
            self.details = None;
            return;
        }

        let store = self.store.read(cx);
        let forb = store.forb.clone();
        let (version_id, loader) = self.fitting(cx);
        let list = cx
            .new(|cx| SelectState::new(Names::new(Vec::new()), None, window, cx).searchable(true));
        let chosen = cx.subscribe(&list, |this, list, _: &SelectEvent<Versions>, cx| {
            let index = list.read(cx).selected_index(cx);
            if let Some(details) = &mut this.details {
                details.chosen = index.map(|it| it.row);
                if details.shows_changelog {
                    this.load_changelog(cx);
                }
            }
            cx.notify();
        });
        let versions = {
            let project = project.clone();
            cx.background_spawn(async move {
                let version_id = version_id.as_deref();
                forb.project_versions(&project, version_id, loader).await
            })
        };
        self.details = Some(Details {
            project: project.clone(),
            page: None,
            changelog: None,
            shows_changelog: false,
            versions: None,
            list,
            chosen: None,
            _loading: cx.spawn_in(window, async move |this, cx| {
                let versions = versions.await;
                let _ = this.update_in(cx, |this, window, cx| {
                    this.show_versions(versions, window, cx);
                });
            }),
            _page: Task::ready(()),
            _changelog: Task::ready(()),
            _chosen: chosen,
        });
        self.load_page(project, cx);
    }

    /// Whether the details of `project` are open.
    fn is_open(&self, project: &Project) -> bool {
        let details = self.details.as_ref();
        details.is_some_and(|it| it.shows(project))
    }

    /// What the store knows an install of `project` by.
    fn key(&self, project: &Project) -> InstallKey {
        InstallKey {
            instance: self.instance.clone(),
            platform: project.platform,
            project: project.id.clone(),
        }
    }

    /// The version of `project` that the instance has, if any.
    fn installed<'a>(&self, project: &Project, store: &'a Store) -> Option<&'a str> {
        // Each world has its own.
        if project.kind == ProjectKind::DataPack {
            return None;
        }
        let found = store
            .installing
            .installed
            .get(self.instance.as_ref()?)?
            .iter()
            .find(|it| it.is_of(project))?;
        Some(&found.version)
    }

    /// The update of `project` in the instance, if there's one.
    fn update<'a>(&self, project: &Project, store: &'a Store) -> Option<&'a Update> {
        if project.kind == ProjectKind::DataPack {
            return None;
        }
        let found = store.found_updates(self.instance.as_ref()?)?;
        found.updates.iter().find(|it| it.installed.is_of(project))
    }

    /// Installs a project, after asking for the world if it's a data pack.
    fn install(
        &self,
        project: Project,
        version: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let instance = self.instance.clone();
        if project.kind == ProjectKind::DataPack
            && let Some(id) = &instance
        {
            choose_world(project, version, id, window, cx);
            return;
        }
        if instance.is_none() && version.is_none() && self.wanted != (None, None) {
            self.install_fitting(project, cx);
            return;
        }
        self.store.update(cx, |store, cx| {
            store.install(project, version, instance, None, cx);
        });
    }

    /// The version of Minecraft and the mod loader that projects have to work with.
    fn fitting(&self, cx: &App) -> (Option<String>, Option<LoaderKind>) {
        let Some(id) = &self.instance else {
            return self.wanted.clone();
        };
        let instance = self.store.read(cx).instances.get(id);
        let version_id = instance.map(|it| it.version_id.clone());
        (version_id, instance.and_then(Instance::loader_kind))
    }

    /// Installs the best version of a modpack that's for what the player chose.
    fn install_fitting(&self, project: Project, cx: &mut Context<Self>) {
        let (version_id, loader) = self.wanted.clone();
        let (forb, wanted) = (Store::forb(cx), project.clone());
        let versions = async move {
            let mut versions = forb
                .project_versions(&wanted, version_id.as_deref(), None)
                .await?;
            // Not every author on CurseForge says which one a modpack has.
            versions.retain(|version| {
                version.loaders.is_empty()
                    || loader.is_none_or(|loader| version.loaders.contains(&loader))
            });
            let best = ProjectVersion::best(&versions).and_then(|it| versions.into_iter().nth(it));
            let nothing = || ForbError::NothingFits(wanted.name.clone());
            ForbResult::Ok(best.ok_or_else(nothing)?.id)
        };
        ui::run(cx, versions, |this, version, cx| match version {
            Ok(version) => this.store.update(cx, |store, cx| {
                store.install(project, Some(version), None, None, cx);
            }),
            Err(error) => ui::show_problem(error, cx),
        })
        .detach();
    }
}

/// Asks which world gets a data pack.
fn choose_world(
    project: Project,
    version: Option<String>,
    id: &InstanceId,
    window: &mut Window,
    cx: &mut App,
) {
    let into = id.clone();
    ui::with_content(id, window, cx, move |content, window, cx| {
        let worlds = content.map(|it| it.worlds).unwrap_or_default();
        ui::choose_world(
            worlds,
            move |world, cx| {
                let (project, version, id) = (project.clone(), version.clone(), into.clone());
                Store::global(cx).update(cx, |store, cx| {
                    store.install(project, version, Some(id), Some(world), cx);
                });
            },
            window,
            cx,
        );
    });
}

impl Render for Browser {
    /// Draws the search with its results, and the open project next to them if there's space.
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // There's no room for both next to each other.
        let is_narrow = widgets::content_size(window).width < px(980.);
        let details = self
            .details
            .as_ref()
            .map(|it| self.details(it, cx).into_any_element());
        let shows_list = !is_narrow || details.is_none();
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(div().flex_none().pb(px(8.)).child(self.controls(cx)))
            .child(
                widgets::row(cx)
                    .items_stretch()
                    .flex_1()
                    .min_h_0()
                    .gap(px(20.))
                    .children(shows_list.then(|| {
                        div()
                            .id("results")
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll)
                            .pb(px(16.))
                            .child(self.results(cx))
                    }))
                    .children(details.map(|it| div().flex_1().min_w_0().h_full().child(it))),
            )
    }
}
