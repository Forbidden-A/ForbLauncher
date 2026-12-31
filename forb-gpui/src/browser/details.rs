//! One project: its page, pictures and versions.

use forb_core::{
    ForbResult, FoundProjects, InstalledProject, LinkKind, PageText, Project, ProjectPage,
    ProjectVersion,
};
use gpui_kit::{
    base::IndexPath,
    component::{
        ActiveTheme, Disableable, Icon, IconName, Sizable,
        button::{Button, ButtonVariants},
        select::{Select, SelectState},
        spinner::Spinner,
    },
    *,
};
use std::iter;

use super::Browser;
use crate::{
    names::Names,
    store::{Install, ModUpdates, Page, Store},
    texts::{Texts, texts},
    theme::{RADIUS, look},
    ui, viewer,
    website_text::website_text,
    widgets,
};

/// How many pictures a project's page shows.
const PICTURES: usize = 12;

/// The names in the menu with the versions.
pub(super) type Versions = Names;

/// The project that the player clicked, with its versions to choose from.
pub(super) struct Details {
    pub(super) project: Project,
    /// `None` until it's there.
    pub(super) page: Option<ForbResult<ProjectPage>>,
    /// What's new in the chosen version, or `None` until it's there.
    pub(super) changelog: Option<ForbResult<PageText>>,
    pub(super) shows_changelog: bool,
    /// `None` until they're there.
    pub(super) versions: Option<Vec<ProjectVersion>>,
    /// The menu with `versions`.
    pub(super) list: Entity<SelectState<Versions>>,
    /// The place of the chosen one in `versions`.
    pub(super) chosen: Option<usize>,
    pub(super) _loading: Task<()>,
    pub(super) _page: Task<()>,
    pub(super) _changelog: Task<()>,
    pub(super) _chosen: Subscription,
}

impl Details {
    /// Whether these are the details of `project`.
    pub(super) fn shows(&self, project: &Project) -> bool {
        self.project.platform == project.platform && self.project.id == project.id
    }

    /// The version that the player chose, if there's one.
    fn chosen_version(&self) -> Option<&ProjectVersion> {
        self.versions.as_ref()?.get(self.chosen?)
    }
}

impl Browser {
    /// Loads what the page of the open project says.
    pub(super) fn load_page(&mut self, project: &Project, cx: &mut Context<Self>) {
        let (forb, project) = (self.store.read(cx).forb.clone(), project.clone());
        let wanted = project.clone();
        let loading = ui::run(
            cx,
            async move { forb.project_page(&project).await },
            move |this, page, cx| {
                if let Some(details) = this.details.as_mut().filter(|it| it.shows(&wanted)) {
                    details.page = Some(page);
                    cx.notify();
                }
            },
        );
        if let Some(details) = &mut self.details {
            details._page = loading;
        }
    }

    /// Loads what's new in the chosen version.
    pub(super) fn load_changelog(&mut self, cx: &mut Context<Self>) {
        let forb = self.store.read(cx).forb.clone();
        let Some(details) = &mut self.details else {
            return;
        };
        let Some(version) = details.chosen_version() else {
            return;
        };
        let version = InstalledProject {
            platform: details.project.platform,
            project: details.project.id.clone(),
            version: version.id.clone(),
        };
        details.changelog = None;
        details._changelog = ui::run(
            cx,
            async move { forb.changelog(&version).await },
            |this, text, cx| {
                if let Some(details) = &mut this.details {
                    details.changelog = Some(text);
                    cx.notify();
                }
            },
        );
    }

    /// Shows what a search found, after the projects that are there already unless `skip` is 0.
    pub(super) fn show(
        &mut self,
        found: ForbResult<FoundProjects>,
        skip: usize,
        cx: &mut Context<Self>,
    ) {
        cx.notify();
        if skip == 0 {
            self.projects.clear();
            self.next = None;
            self.details = None;
            self.forget_icons(cx);
            self.scroll.set_offset(Point::default());
        }
        let found = match found {
            Ok(found) => found,
            Err(error) => {
                self.problem = Some(error);
                return;
            }
        };

        self.next = found.next;
        for origin in found.projects.iter().filter_map(|it| it.icon.clone()) {
            self.load_icon(origin, cx);
        }
        self.projects.extend(found.projects);
    }

    /// Shows the versions of the open project.
    pub(super) fn show_versions(
        &mut self,
        versions: ForbResult<Vec<ProjectVersion>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let versions = match versions {
            Ok(versions) => versions,
            Err(error) => {
                self.details = None;
                ui::show_problem(error, cx);
                return;
            }
        };
        let Some(details) = &mut self.details else {
            return;
        };

        let texts = texts(cx);
        let is_pack = self.instance.is_none();
        let names: Vec<SharedString> = versions
            .iter()
            .map(|it| version_name(it, is_pack, texts))
            .map(Into::into)
            .collect();
        details.chosen = ProjectVersion::best(&versions);
        details.versions = Some(versions);
        let chosen = details.chosen.map(IndexPath::new);
        details.list.update(cx, |list, cx| {
            list.set_items(Names::new(names), window, cx);
            list.set_selected_index(chosen, window, cx);
        });
        cx.notify();
    }

    /// What's at the end of a project's line, e.g., the button that installs it.
    pub(super) fn action(
        &self,
        index: usize,
        project: &Project,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let texts = texts(cx);
        let store = self.store.read(cx);
        let key = self.key(project);
        let button = Button::new(("install", index)).flex_none();
        match store.installing.installs.get(&key) {
            Some(Install::Running { .. }) => {
                let percent = store.install_fraction(project).map(|it| (it * 100.) as u32);
                let label = match percent {
                    Some(percent) => (texts.common.installing)(percent),
                    None => texts.common.starting.into(),
                };
                button
                    .custom(widgets::quiet_accent(cx))
                    .label(label)
                    .tooltip(texts.common.cancel)
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        Store::global(cx).update(cx, |store, cx| store.cancel_install(&key, cx));
                    })
                    .into_any_element()
            }
            Some(Install::Made(id)) if store.instances.get(id).is_some() => {
                let page = Page::Instance(id.clone());
                button
                    .label(texts.common.open)
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        let page = page.clone();
                        Store::global(cx).update(cx, |store, cx| store.open(page, cx));
                    })
                    .into_any_element()
            }
            _ if let Some(id) = &self.instance
                && let Some(update) = self.update(project, store) =>
            {
                let (id, update) = (id.clone(), update.clone());
                let updates = store.installing.updates.get(&id);
                button
                    .label(texts.common.update)
                    .loading(updates.is_some_and(ModUpdates::installing))
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        Store::global(cx)
                            .update(cx, |store, cx| store.update_mod(&id, &update, cx));
                    })
                    .into_any_element()
            }
            _ if self.installed(project, store).is_some() => widgets::row(cx)
                .flex_none()
                .gap(px(6.))
                .text_color(cx.theme().muted_foreground)
                .child(Icon::new(IconName::Check).text_color(look(cx).green))
                .child(texts.common.installed)
                .into_any_element(),
            _ => {
                let project = project.clone();
                button
                    .label(texts.common.install)
                    .accessibility_label(format!("{}: {}", texts.common.install, project.name))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.install(project.clone(), None, window, cx);
                    }))
                    .into_any_element()
            }
        }
    }

    /// The menu with the versions of the open project, and the button that installs one.
    pub(super) fn versions(&self, project: &Project, cx: &mut Context<Self>) -> Div {
        let texts = texts(cx);
        let store = self.store.read(cx);
        let details = self.details.as_ref();
        let versions = details.and_then(|it| it.versions.as_ref());
        let chosen = details
            .and_then(|it| versions?.get(it.chosen?))
            .map(|it| it.id.clone());
        let installed = self.installed(project, store);
        let running = matches!(
            store.installing.installs.get(&self.key(project)),
            Some(Install::Running { .. })
        );
        let pointless = running || chosen.is_none() || installed == chosen.as_deref();

        let install = {
            let project = project.clone();
            Button::new("install-version")
                .label(texts.browser.install_version)
                .disabled(pointless)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.install(project.clone(), chosen.clone(), window, cx);
                }))
        };
        let list = details.filter(|_| versions.is_some()).map(|details| {
            div().w(px(260.)).child(
                Select::new(&details.list)
                    .placeholder(texts.common.version)
                    .search_placeholder(texts.common.search),
            )
        });
        let empty = versions.is_some_and(Vec::is_empty);

        let line = widgets::row(cx).flex_wrap().gap(px(8.));
        if empty {
            let nothing = (texts.errors.error_nothing_fits)(&project.name);
            line.child(widgets::note(nothing, cx))
        } else if versions.is_none() {
            line.child(Spinner::new())
        } else {
            line.children(list).child(install)
        }
    }

    /// The page of the open project.
    pub(super) fn details(&self, details: &Details, cx: &mut Context<Self>) -> impl IntoElement {
        let texts = texts(cx);
        let project = &details.project;
        let page = details.page.as_ref().and_then(|it| it.as_ref().ok());
        let updated = page
            .and_then(|it| it.updated)
            .map(|it| (texts.browser.updated_ago)(widgets::since(it)));
        let license = page.and_then(|it| it.license.clone());
        let downloads = (texts.browser.downloads)(&texts.short_number(project.downloads));
        let facts = iter::once(downloads).chain(updated).chain(license);

        let choose = ui::on_choice(cx, |this: &mut Self, changelog, _, cx| {
            if let Some(details) = &mut this.details {
                details.shows_changelog = changelog;
            }
            if changelog {
                this.load_changelog(cx);
            }
        });
        let names = [
            (false, texts.browser.about.into()),
            (true, texts.common.whats_new.into()),
        ];
        let parts = widgets::choices("page-part", names, details.shows_changelog, choose, cx);
        let close = Button::new("close-project")
            .ghost()
            .small()
            .icon(IconName::Close)
            .tooltip(texts.common.close)
            .accessibility_label(texts.common.close)
            .on_click(cx.listener(|this, _, _, cx| {
                this.details = None;
                cx.notify();
            }));

        div()
            .id("project-page")
            .size_full()
            .overflow_y_scroll()
            .px(px(20.))
            .pt(px(8.))
            .pb(px(140.))
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(
                widgets::row(cx)
                    .items_start()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(widgets::heading(20., project.name.clone()))
                            .child(widgets::facts(facts, cx)),
                    )
                    .child(close),
            )
            .child(self.versions(project, cx))
            .children(page.and_then(|it| pictures(it, cx)))
            .child(parts)
            .child(text(details, cx))
            .child(links(project, page, cx))
    }
}

/// The project's own page, and what else its authors link to.
fn links(project: &Project, page: Option<&ProjectPage>, cx: &App) -> Div {
    let texts = texts(cx);
    let links = page.into_iter().flat_map(|it| &it.links).enumerate();
    let address = project.page.clone();
    let website = Button::new("website")
        .link()
        .xsmall()
        .label(project.platform.to_string())
        .on_click(move |_, _, cx| cx.open_url(&address));
    let links = links.map(|(index, (kind, address))| {
        let name = match kind {
            LinkKind::Issues => texts.browser.link_issues.into(),
            LinkKind::Source => texts.browser.link_source.into(),
            LinkKind::Wiki => texts.browser.link_wiki.into(),
            LinkKind::Discord => texts.browser.link_discord.into(),
            LinkKind::Support => format!("♥ {}", forb_texts::host_of(address)),
        };
        let address = address.clone();
        Button::new(("link", index))
            .link()
            .xsmall()
            .label(name)
            .on_click(move |_, _, cx| cx.open_url(&address))
    });
    widgets::row(cx)
        .flex_wrap()
        .gap(px(12.))
        .pt(px(10.))
        .border_t_1()
        .border_color(look(cx).hairline)
        .child(website)
        .children(links)
}

/// The pictures of a project, which can be enlarged.
fn pictures(page: &ProjectPage, cx: &App) -> Option<impl IntoElement + use<>> {
    let look = look(cx);
    let all = page.pictures.iter().take(PICTURES);
    let shown = all.clone().map(|picture| viewer::Shown {
        source: viewer::Source::Website(picture.full_url.clone()),
        title: picture.title.clone(),
    });
    let shown: Vec<_> = shown.collect();
    let pictures = all.enumerate();
    (!page.pictures.is_empty()).then(|| {
        div()
            .id("project-pictures")
            .flex()
            .flex_row()
            .gap(px(8.))
            .overflow_x_scroll()
            .children(pictures.map(|(index, picture)| {
                let shown = shown.clone();
                let title = picture.title.clone().unwrap_or_default();
                div()
                    .id(("picture", index))
                    .flex_none()
                    .h(px(120.))
                    .w(px(200.))
                    .rounded(RADIUS)
                    .overflow_hidden()
                    .bg(look.card)
                    .cursor_pointer()
                    .role(Role::Button)
                    .aria_label(SharedString::from(title))
                    .on_click(move |_, window, cx| {
                        viewer::show(shown.clone(), index, window, cx);
                    })
                    .child(
                        img(picture.url.clone())
                            .size_full()
                            .rounded(RADIUS)
                            .object_fit(ObjectFit::Cover),
                    )
            }))
    })
}

/// What the author wrote, about the project or about the chosen version.
fn text(details: &Details, cx: &App) -> AnyElement {
    let texts = texts(cx);
    let text = if details.shows_changelog {
        details.changelog.as_ref().map(|it| it.as_ref())
    } else {
        let page = details.page.as_ref();
        page.map(|it| it.as_ref().map(|it| &it.text))
    };
    match text {
        None => widgets::row(cx).child(Spinner::new()).into_any_element(),
        Some(Err(error)) => widgets::paragraph(texts.error(error), cx).into_any_element(),
        Some(Ok(text)) => {
            let part = if details.shows_changelog {
                "news"
            } else {
                "about"
            };
            website_text(format!("{part}-{}", details.project.id), text).into_any_element()
        }
    }
}

/// "1.4.0 (beta)", and for modpacks "1.4.0 · Minecraft 1.21.1".
fn version_name(version: &ProjectVersion, is_pack: bool, texts: &Texts) -> String {
    let name = if version.stable {
        version.name.clone()
    } else {
        (texts.common.beta)(&version.name)
    };
    match version.game_versions.last() {
        Some(game) if is_pack => format!("{name} · {}", texts.game_version(game)),
        _ => name,
    }
}
