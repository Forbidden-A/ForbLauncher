//! A dialog with every version of a project, and what's new in each one.

use forb_core::{
    ForbError, ForbResult, InstalledProject, Instance, InstanceId, LoaderKind, PageText, Project,
    ProjectKind, ProjectVersion,
};
use gpui_kit::{
    component::{
        Disableable, WindowExt,
        button::{Button, ButtonVariants},
        spinner::Spinner,
    },
    prelude::FluentBuilder,
    *,
};
use std::ops::Range;

use crate::{
    full_text::full_text,
    store::Store,
    texts::texts,
    theme::{RADIUS, look},
    ui,
    website_text::website_text,
    widgets,
};

/// What happens with the version that the player chose.
#[derive(Clone)]
enum Purpose {
    /// It takes the place of the installed one.
    File(InstanceId),
    /// The whole instance moves to it.
    Pack(InstanceId),
    /// The pack is added to an instance that has others.
    AddPack(InstanceId),
}

/// The dialog with the versions of a project.
struct Versions {
    purpose: Purpose,
    project: Option<Project>,
    versions: Option<ForbResult<Vec<ProjectVersion>>>,
    /// The ID of the version that's there now.
    installed: Option<String>,
    chosen: Option<usize>,
    changelog: Option<ForbResult<PageText>>,
    _loading: Task<()>,
    _changelog: Task<()>,
}

/// Lets the player choose another version of a mod or pack in an instance.
pub(crate) fn show_for_file(
    id: &InstanceId,
    installed: &InstalledProject,
    kind: ProjectKind,
    window: &mut Window,
    cx: &mut App,
) {
    let store = Store::global(cx).read(cx);
    let instance = store.instances.get(id);
    let version_id = instance.map(|it| it.version_id.clone());
    let loader = instance.and_then(Instance::loader_kind);
    let purpose = Purpose::File(id.clone());
    show(
        purpose,
        installed.clone(),
        kind,
        version_id,
        loader,
        window,
        cx,
    );
}

/// Lets the player choose another version of the modpack that an instance is from.
pub(crate) fn show_for_pack(
    id: &InstanceId,
    installed: &InstalledProject,
    window: &mut Window,
    cx: &mut App,
) {
    let purpose = Purpose::Pack(id.clone());
    let kind = ProjectKind::Modpack;
    show(purpose, installed.clone(), kind, None, None, window, cx);
}

/// Asks for the link of a modpack, then for its version.
pub(crate) fn ask_for_pack(id: &InstanceId, window: &mut Window, cx: &mut App) {
    let id = id.clone();
    let texts = texts(cx);
    ui::ask_text(
        texts.files.add_pack,
        Some(texts.files.pack_link_hint.into()),
        "",
        texts.common.next,
        move |link, window, cx| {
            let id = id.clone();
            let forb = Store::forb(cx);
            let found = async move { forb.project_from_link(&link).await };
            ui::run_in(window, cx, found, move |found, window, cx| match found {
                Ok((project, _)) if project.kind == ProjectKind::Modpack => {
                    show_to_add(&id, project, window, cx);
                }
                Ok((project, _)) => ui::show_problem(ForbError::NotAProject(project.page), cx),
                Err(error) => ui::show_problem(error, cx),
            });
        },
        window,
        cx,
    );
}

/// Lets the player choose the version of a modpack that's added to an instance.
fn show_to_add(id: &InstanceId, project: Project, window: &mut Window, cx: &mut App) {
    let store = Store::global(cx).read(cx);
    let version_id = store.instances.get(id).map(|it| it.version_id.clone());
    let wanted = InstalledProject {
        platform: project.platform,
        project: project.id,
        version: String::new(),
    };
    let purpose = Purpose::AddPack(id.clone());
    let kind = ProjectKind::Modpack;
    show(purpose, wanted, kind, version_id, None, window, cx);
}

/// Shows the dialog for a project.
fn show(
    purpose: Purpose,
    installed: InstalledProject,
    kind: ProjectKind,
    version_id: Option<String>,
    loader: Option<LoaderKind>,
    window: &mut Window,
    cx: &mut App,
) {
    let view = cx.new(|cx| Versions::new(purpose, installed, kind, version_id, loader, cx));
    let title = texts(cx).common.other_version;
    ui::show_tall_view(title, px(700.), view, window, cx);
}

impl Versions {
    /// Loads the project and the versions that fit.
    fn new(
        purpose: Purpose,
        installed: InstalledProject,
        kind: ProjectKind,
        version_id: Option<String>,
        loader: Option<LoaderKind>,
        cx: &mut Context<Self>,
    ) -> Self {
        let forb = Store::forb(cx);
        let InstalledProject {
            platform,
            project,
            version,
        } = installed;
        let loading = async move {
            let found = forb.projects(platform, &[project]).await?;
            let missing = || ForbError::NothingFits(platform.to_string());
            let mut project = found.into_iter().next().ok_or_else(missing)?;
            project.kind = kind;
            let versions = forb
                .project_versions(&project, version_id.as_deref(), loader)
                .await?;
            ForbResult::Ok((project, versions))
        };
        Self {
            purpose,
            project: None,
            versions: None,
            installed: Some(version),
            chosen: None,
            changelog: None,
            _loading: ui::run(cx, loading, |this, found, cx| match found {
                Ok((project, versions)) => {
                    this.project = Some(project);
                    this.versions = Some(Ok(versions));
                    this.choose(0, cx);
                }
                Err(error) => this.versions = Some(Err(error)),
            }),
            _changelog: Task::ready(()),
        }
    }

    /// Chooses a version and loads what's new in it.
    fn choose(&mut self, index: usize, cx: &mut Context<Self>) {
        let versions = self.versions.as_ref().and_then(|it| it.as_ref().ok());
        let Some(version) = versions.and_then(|it| it.get(index)) else {
            return;
        };
        self.chosen = Some(index);
        self.changelog = None;
        cx.notify();
        let Some(project) = &self.project else {
            return;
        };
        let version = InstalledProject {
            platform: project.platform,
            project: project.id.clone(),
            version: version.id.clone(),
        };
        self._changelog = load_changelog(
            version,
            |this: &mut Self, text| this.changelog = Some(text),
            cx,
        );
    }

    /// Does what the dialog is for with the chosen version.
    fn use_chosen(&self, window: &mut Window, cx: &mut Context<Self>) {
        let versions = self.versions.as_ref().and_then(|it| it.as_ref().ok());
        let version = versions.and_then(|it| it.get(self.chosen?));
        let (Some(version), Some(project)) = (version, self.project.clone()) else {
            return;
        };
        let version = version.id.clone();
        let purpose = self.purpose.clone();
        window.close_dialog(cx);
        Store::global(cx).update(cx, |store, cx| match purpose {
            Purpose::File(id) => store.install(project, Some(version), Some(id), None, cx),
            Purpose::Pack(id) => store.run_file_command(cx, move |forb| async move {
                forb.change_pack_version(&id, &version).await
            }),
            Purpose::AddPack(id) => store.run_file_command(cx, move |forb| async move {
                forb.add_pack(&id, &project, &version).await
            }),
        });
    }
}

/// Loads what's new in a version, and gives it to `show`.
pub(crate) fn load_changelog<V: 'static>(
    version: InstalledProject,
    show: impl FnOnce(&mut V, ForbResult<PageText>) + 'static,
    cx: &mut Context<V>,
) -> Task<()> {
    let forb = Store::forb(cx);
    ui::run(
        cx,
        async move { forb.changelog(&version).await },
        |this, text, _| show(this, text),
    )
}

/// What's new in a version, while it loads and after.
pub(crate) fn changelog(id: &str, text: Option<&ForbResult<PageText>>, cx: &App) -> AnyElement {
    match text {
        None => widgets::row(cx).child(Spinner::new()).into_any_element(),
        Some(Err(error)) => widgets::paragraph(texts(cx).error(error), cx).into_any_element(),
        Some(Ok(PageText::Markdown(text) | PageText::Html(text))) if text.trim().is_empty() => {
            widgets::note(texts(cx).versions.no_changelog, cx).into_any_element()
        }
        Some(Ok(text)) => website_text(format!("changelog-{id}"), text).into_any_element(),
    }
}

impl Render for Versions {
    /// Draws the versions, and what's new in the chosen one.
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let texts = texts(cx);
        let page = div().size_full().flex().flex_col().gap(px(12.));
        let versions = match widgets::loaded(&self.versions, cx) {
            Ok(versions) => versions.clone(),
            Err(placeholder) => return page.child(placeholder),
        };
        if versions.is_empty() {
            let name = self.project.as_ref().map(|it| it.name.as_str());
            let nothing = (texts.errors.error_nothing_fits)(name.unwrap_or_default());
            return page.child(widgets::paragraph(nothing, cx));
        }

        let chosen = self.chosen.and_then(|it| versions.get(it)).cloned();
        let is_installed = chosen.as_ref().map(|it| &it.id) == self.installed.as_ref();
        let installed = self.installed.clone();
        let current = self.chosen;
        let count = versions.len();
        let rows = cx.processor(move |_, range: Range<usize>, _, cx| {
            let rows = range.map(|index| {
                let version = &versions[index];
                let is_installed = Some(&version.id) == installed.as_ref();
                version_row(index, version, is_installed, current == Some(index), cx)
            });
            rows.collect::<Vec<_>>()
        });
        let id = chosen.as_ref().map(|it| it.id.clone()).unwrap_or_default();
        let text = changelog(&id, self.changelog.as_ref(), cx);
        let label = match self.purpose {
            Purpose::File(_) | Purpose::Pack(_) => texts.versions.use_version,
            Purpose::AddPack(_) => texts.common.add,
        };
        let hint = match self.purpose {
            Purpose::Pack(_) => Some(texts.versions.pack_version_hint),
            Purpose::AddPack(_) => Some(texts.versions.add_pack_hint),
            Purpose::File(_) => None,
        };

        page.child(
            widgets::row(cx)
                .items_stretch()
                .flex_1()
                .min_h_0()
                .gap(px(16.))
                .child(
                    uniform_list("versions", count, rows)
                        .w(px(240.))
                        .flex_none()
                        .h_full(),
                )
                .child(
                    div()
                        .id("changelog")
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .overflow_y_scroll()
                        .child(text),
                ),
        )
        .children(hint.map(|it| widgets::hint(it, cx)))
        .child(
            widgets::row(cx).justify_end().child(
                Button::new("use-version")
                    .primary()
                    .label(label)
                    .disabled(chosen.is_none() || is_installed)
                    .on_click(cx.listener(|this, _, window, cx| this.use_chosen(window, cx))),
            ),
        )
    }
}

/// One version in the list, which a click chooses.
fn version_row(
    index: usize,
    version: &ProjectVersion,
    is_installed: bool,
    is_chosen: bool,
    cx: &mut Context<Versions>,
) -> impl IntoElement + use<> {
    let texts = texts(cx);
    let game = version.game_versions.last().cloned();
    let ago = version
        .released
        .map(|it| (texts.common.ago)(widgets::since(it)));
    let here = is_installed.then(|| texts.common.installed.to_owned());
    let name = if version.stable {
        version.name.clone()
    } else {
        (texts.common.beta)(&version.name)
    };
    div()
        .id(("version", index))
        .w_full()
        .px(px(10.))
        .py(px(5.))
        .rounded(RADIUS)
        .cursor_pointer()
        .when(is_chosen, |it| it.bg(look(cx).selected))
        .tab_index(0)
        .role(Role::Button)
        .aria_label(SharedString::from(&name))
        .aria_selected(is_chosen)
        .border_1()
        .border_color(transparent_black())
        .focus_visible(|it| it.border_color(look(cx).green))
        .on_click(cx.listener(move |this, _, _, cx| this.choose(index, cx)))
        .child(div().truncate().child(full_text(name)))
        .child(widgets::facts(here.into_iter().chain(game).chain(ago), cx))
}
