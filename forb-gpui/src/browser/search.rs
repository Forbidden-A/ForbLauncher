//! The search, and what it finds.

use std::{iter, time::Duration};

use forb_core::{
    ForbError, IncludedVersions, InstanceId, LoaderKind, Platform, Project, ProjectKind,
    ProjectSearch, ProjectSort,
};
use gpui_kit::{
    component::{
        ActiveTheme, Disableable, Icon, IconName, Sizable,
        button::{Button, ButtonVariants},
        input::Input,
        menu::DropdownMenu,
        spinner::Spinner,
    },
    prelude::FluentBuilder,
    *,
};

use super::{Browser, ICON_SIDE, ICON_SIZE};
use crate::{
    from_website,
    full_text::full_text,
    pages::files::add_loader_button,
    pictures,
    store::Page,
    texts::texts,
    theme::{RADIUS, look},
    ui::{self, on_store},
    widgets,
};

/// How long to wait for the next key press before searching.
pub(super) const SEARCH_DELAY: Duration = Duration::from_millis(350);

impl Browser {
    /// Loads the categories for the current platform and kind of project.
    pub(super) fn load_categories(&mut self, cx: &mut Context<Self>) {
        self.categories.clear();
        self.chosen_categories.clear();
        let forb = self.store.read(cx).forb.clone();
        let (platform, kind) = (self.platform, self.kind);
        let found = cx.background_spawn(async move { forb.categories(platform, kind).await });
        cx.spawn(async move |this, cx| {
            // Without them, there's only no filter.
            let found = found.await.unwrap_or_default();
            let _ = this.update(cx, |this, cx| {
                if (this.platform, this.kind) == (platform, kind) {
                    this.categories = found;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Searches after `delay`, taking the place of a running search.
    pub(super) fn search(&mut self, skip: usize, delay: Duration, cx: &mut Context<Self>) {
        cx.notify();
        self.problem = None;
        self.searching = None;

        let store = self.store.read(cx);
        let (version_id, loader) = self.fitting(cx);
        let search = ProjectSearch {
            platform: self.platform,
            kind: self.kind,
            text: ui::text_of(&self.text, cx),
            version_id,
            loader,
            categories: self.chosen_categories.clone(),
            sort: self.sort,
            skip,
        };
        let forb = store.forb.clone();
        self.searching = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            let found = cx
                .background_spawn(async move { forb.search_projects(&search).await })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.searching = None;
                this.show(found, skip, cx);
            });
        }));
    }

    /// Loads the icon of a project.
    pub(super) fn load_icon(&mut self, origin: String, cx: &mut Context<Self>) {
        let forb = self.store.read(cx).forb.clone();
        let icon = {
            let origin = origin.clone();
            cx.background_spawn(async move {
                let bytes = forb.fetch_picture(&origin).await.ok()?;
                pictures::small_bytes(bytes, ICON_SIZE)
            })
        };
        self.loading_icons.push(cx.spawn(async move |this, cx| {
            // One that can't be loaded stays an empty tile.
            if let Some(icon) = icon.await {
                let _ = this.update(cx, |this, cx| {
                    this.icons.insert(origin, icon);
                    cx.notify();
                });
            }
        }));
    }

    /// The search field, with everything that narrows the search.
    pub(super) fn controls(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let texts = texts(cx);
        let instances = &self.store.read(cx).instances;
        let instance = self.instance.as_ref().and_then(|id| instances.get(id));
        let kinds = ProjectKind::all_for(instance);
        let page = cx.weak_entity();
        let choose_kind = move |kind, _: &mut Window, cx: &mut App| {
            let _ = page.update(cx, |this, cx| {
                this.kind = kind;
                this.load_categories(cx);
                this.search(0, Duration::ZERO, cx);
            });
        };
        let page = cx.weak_entity();
        let choose_platform = move |platform, _: &mut Window, cx: &mut App| {
            let _ = page.update(cx, |this, cx| {
                this.platform = platform;
                this.load_categories(cx);
                this.search(0, Duration::ZERO, cx);
            });
        };
        let platforms = Platform::ALL.map(|it| (it, it.to_string().into()));
        let names = kinds
            .iter()
            .map(|kind| (*kind, texts.project_kinds(*kind).into()));
        let icon = Icon::new(IconName::Search).text_color(cx.theme().muted_foreground);
        let several = kinds.len() > 1;
        let search = widgets::row(cx)
            .gap(px(8.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(Input::new(&self.text).prefix(icon).cleanable(true)),
            )
            .children(self.instance.is_none().then(|| self.version_button(cx)))
            .children(self.instance.is_none().then(|| self.loader_button(cx)))
            .child(self.category_button(cx))
            .child(self.sort_button(cx));
        let choices = widgets::row(cx)
            .flex_wrap()
            .gap(px(8.))
            .children(several.then(|| widgets::choices("kind", names, self.kind, choose_kind, cx)))
            .child(widgets::choices(
                "platform",
                platforms,
                self.platform,
                choose_platform,
                cx,
            ));
        div()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(search)
            .child(choices)
    }

    /// Chooses the version of Minecraft that modpacks should be for.
    fn version_button(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let any = texts(cx).any_version;
        let versions = self.store.read(cx).versions.as_ref();
        let ids = versions.map(|it| {
            let releases = it.to_choose(IncludedVersions::default(), None);
            releases.iter().map(|it| it.id.clone()).collect::<Vec<_>>()
        });
        let ids = ids.unwrap_or_default();
        let (chosen, page) = (self.wanted.0.clone(), cx.weak_entity());
        Button::new("wanted-version")
            .ghost()
            .small()
            .label(chosen.clone().unwrap_or_else(|| any.into()))
            .dropdown_caret(true)
            .disabled(ids.is_empty())
            .dropdown_menu(move |menu, _, _| {
                let choices = iter::once(None).chain(ids.iter().cloned().map(Some));
                choices.fold(menu.scrollable(true).max_h(px(360.)), |menu, id| {
                    let page = page.clone();
                    let is_chosen = id == chosen;
                    let name = id.clone().unwrap_or_else(|| any.into());
                    let item = ui::item(name, move |_, cx| {
                        let _ = page.update(cx, |this, cx| {
                            this.wanted.0.clone_from(&id);
                            this.search(0, Duration::ZERO, cx);
                        });
                    });
                    menu.item(item.checked(is_chosen))
                })
            })
    }

    /// Chooses the mod loader that modpacks should be for.
    fn loader_button(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let any = texts(cx).any_loader;
        let name = move |it: Option<LoaderKind>| match it {
            Some(kind) => kind.to_string(),
            None => any.into(),
        };
        let (chosen, page) = (self.wanted.1, cx.weak_entity());
        Button::new("wanted-loader")
            .ghost()
            .small()
            .label(name(chosen))
            .dropdown_caret(true)
            .dropdown_menu(move |menu, _, _| {
                let choices = iter::once(None).chain(LoaderKind::ALL.map(Some));
                choices.fold(menu, |menu, kind| {
                    let page = page.clone();
                    let item = ui::item(name(kind), move |_, cx| {
                        let _ = page.update(cx, |this, cx| {
                            this.wanted.1 = kind;
                            this.search(0, Duration::ZERO, cx);
                        });
                    });
                    menu.item(item.checked(kind == chosen))
                })
            })
    }

    /// The menu with the categories.
    fn category_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let texts = texts(cx);
        let (all, chosen) = (self.categories.clone(), self.chosen_categories.clone());
        let label = match chosen.len() {
            0 => texts.categories.to_owned(),
            count => format!("{} · {count}", texts.categories),
        };
        let page = cx.weak_entity();
        Button::new("categories")
            .ghost()
            .small()
            .label(label)
            .dropdown_caret(true)
            .disabled(all.is_empty())
            .dropdown_menu(move |menu, _, _| {
                let items = all.iter().map(|category| {
                    let (page, id) = (page.clone(), category.id.clone());
                    ui::item(category.name.clone(), move |_, cx| {
                        let _ = page.update(cx, |this, cx| this.toggle_category(&id, cx));
                    })
                    .checked(chosen.contains(&category.id))
                });
                items.fold(menu.scrollable(true).max_h(px(360.)), |menu, item| {
                    menu.item(item)
                })
            })
    }

    /// Chooses a category or not anymore, then searches again.
    fn toggle_category(&mut self, id: &str, cx: &mut Context<Self>) {
        let before = self.chosen_categories.len();
        self.chosen_categories.retain(|it| it != id);
        if self.chosen_categories.len() == before {
            self.chosen_categories.push(id.to_owned());
        }
        self.search(0, Duration::ZERO, cx);
    }

    /// The menu with the orders.
    fn sort_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let texts = texts(cx);
        let (chosen, page) = (self.sort, cx.weak_entity());
        let name = move |sort| match sort {
            ProjectSort::Best => texts.sort_best,
            ProjectSort::Downloads => texts.sort_downloads,
            ProjectSort::Updated => texts.sort_updated,
            ProjectSort::Newest => texts.sort_newest,
        };
        Button::new("sort-projects")
            .ghost()
            .small()
            .label(name(chosen))
            .dropdown_caret(true)
            .dropdown_menu(move |menu, _, _| {
                let items = ProjectSort::ALL.map(|sort| {
                    let page = page.clone();
                    ui::item(name(sort), move |_, cx| {
                        let _ = page.update(cx, |this, cx| {
                            this.sort = sort;
                            this.search(0, Duration::ZERO, cx);
                        });
                    })
                    .checked(sort == chosen)
                });
                items.into_iter().fold(menu, |menu, item| menu.item(item))
            })
    }

    /// The instance, if mods can't work in it.
    fn without_loader(&self, cx: &App) -> Option<InstanceId> {
        let instance = self.store.read(cx).instances.get(self.instance.as_ref()?)?;
        let is_missing = self.kind == ProjectKind::Mod && instance.loader.is_none();
        is_missing.then(|| instance.id.clone())
    }

    /// The projects that were found, or why there are none.
    pub(super) fn results(&self, cx: &mut Context<Self>) -> AnyElement {
        let texts = texts(cx);
        let quiet = |text: String, cx: &App| {
            let text = widgets::quiet(text, cx);
            widgets::narrow(px(560.), text, cx).pt(px(8.))
        };

        if let Some(id) = self.without_loader(cx) {
            let button = add_loader_button(id, cx);
            return div()
                .child(quiet(texts.error_no_loader.into(), cx))
                .child(button)
                .into_any_element();
        }

        let searching = self.searching.is_some();
        let rows: Vec<_> = self
            .projects
            .iter()
            .enumerate()
            .map(|(index, project)| self.project(index, project, cx).into_any_element())
            .collect();
        let empty = rows.is_empty() && self.problem.is_none();
        let skip = self.next.filter(|_| !searching && self.problem.is_none());
        let more = skip.map(|skip| {
            let more = Button::new("more")
                .label(texts.show_more)
                .on_click(cx.listener(move |this, _, _, cx| this.search(skip, Duration::ZERO, cx)));
            widgets::row(cx).pt(px(16.)).child(more)
        });
        let problem = self.problem.as_ref().map(|problem| {
            let again = Button::new("again")
                .label(texts.try_again)
                .on_click(cx.listener(|this, _, _, cx| {
                    let skip = this.next.unwrap_or(0);
                    this.search(skip, Duration::ZERO, cx);
                }));
            let needs_key = matches!(
                problem,
                ForbError::NoCurseForgeKey | ForbError::WrongCurseForgeKey
            );
            let settings = needs_key.then(|| {
                Button::new("open-settings")
                    .label(texts.settings)
                    .on_click(on_store(|store, cx| store.open(Page::Settings, cx)))
            });
            let website = needs_key.then(|| {
                Button::new("open-website")
                    .label(texts.open_website)
                    .on_click(cx.listener(|this, _, window, cx| {
                        let text = ui::text_of(&this.text, cx);
                        let id = this.instance.clone();
                        from_website::open_curseforge(id, this.kind, &text, window, cx);
                    }))
            });
            quiet(texts.error(problem), cx)
                .flex_col()
                .items_start()
                .gap(px(12.))
                .child(
                    widgets::row(cx)
                        .gap(px(8.))
                        .children(settings)
                        .child(again)
                        .children(website),
                )
        });

        div()
            .flex()
            .flex_col()
            .children(rows)
            .children(more)
            .children(problem)
            .when(searching, |it| {
                it.child(widgets::row(cx).pt(px(16.)).child(Spinner::new()))
            })
            .when(empty && !searching, |it| {
                it.child(quiet(texts.nothing_found.into(), cx))
            })
            .into_any_element()
    }

    /// One project in the list.
    pub(super) fn project(&self, index: usize, project: &Project, cx: &mut Context<Self>) -> Div {
        let texts = texts(cx);
        let look = look(cx);
        let icon = project.icon.as_ref().and_then(|it| self.icons.get(it));
        let icon = icon.map(|icon| {
            img(icon.clone())
                .size_full()
                .rounded(RADIUS)
                .object_fit(ObjectFit::Cover)
        });
        let is_open = self.is_open(project);
        let downloads = (texts.downloads)(&texts.short_number(project.downloads));
        let facts = [project.author.clone(), downloads]
            .into_iter()
            .filter(|it| !it.is_empty());
        let clicked = project.clone();

        let line = widgets::row(cx).id(("project", index));
        let line = widgets::pressable(line, project.name.clone(), cx)
            .gap(px(14.))
            .py(px(10.))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, window, cx| this.toggle(&clicked, window, cx)))
            .child(
                div()
                    .flex_none()
                    .size(ICON_SIDE)
                    .rounded(RADIUS)
                    .bg(look.card)
                    .children(icon),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        widgets::row(cx)
                            .gap(px(10.))
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(full_text(project.name.clone())),
                            )
                            .child(widgets::facts(facts, cx).flex_none()),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_color(cx.theme().muted_foreground)
                            .child(full_text(one_line(&project.summary))),
                    ),
            )
            .child(self.action(index, project, cx));
        div()
            .border_b_1()
            .border_color(look.hairline)
            .when(is_open, |it| it.bg(look.selected))
            .child(line)
    }
}

/// `text` without line breaks, which would make its row higher than others.
fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}
