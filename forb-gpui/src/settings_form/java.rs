//! Java, its memory and arguments.

use std::{iter, path::PathBuf, time::Duration};

use forb_core::{ArgumentProblem, InstanceId, JavaChoice, JavaReason, JavaVendor, KosmicKrisp};
use gpui_kit::{
    component::{Sizable, button::Button, menu::DropdownMenu, switch::Switch},
    *,
};

use super::{SettingsForm, with_text};
use crate::{
    full_text::full_text,
    store::Store,
    texts::{Texts, texts},
    theme::look,
    ui::{self, Wanted},
    widgets,
};

/// How long to wait for the next key press before Java looks at the arguments.
const CHECK_DELAY: Duration = Duration::from_millis(700);

/// How many megabytes the slider for the memory moves at once.
pub(super) const MEMORY_STEP: f32 = 512.;
/// The least megabytes that the player can choose.
pub(super) const LEAST_MEMORY: f32 = 1024.;
/// Where the slider for the memory starts without a choice, in megabytes.
pub(crate) const DEFAULT_MEMORY: u32 = 4096;
/// How many megabytes this computer has if the system doesn't say it.
pub(super) const ASSUMED_MEMORY: u64 = 16 * 1024;

/// The Java that the player can choose.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum JavaKind {
    Forbs,
    From(JavaVendor),
    Own,
}

impl SettingsForm {
    /// Asks Java about the arguments once the player stops typing.
    pub(super) fn check_arguments(&mut self, cx: &mut Context<Self>) {
        let arguments = self.settings.java_arguments.clone().unwrap_or_default();
        if arguments.is_empty() {
            self.argument_problems.clear();
            self.checking_arguments = Task::ready(());
            return;
        }
        let everywhere = self.global.as_ref().and_then(|it| it.java.clone());
        let java = self.settings.java.clone().or(everywhere);
        let (forb, id) = (Store::forb(cx), self.instance.clone());
        let timer = cx.background_executor().timer(CHECK_DELAY);
        let check = cx.background_spawn(async move {
            timer.await;
            forb.check_java_arguments(arguments, java.as_ref(), id.as_ref())
                .await
        });
        self.checking_arguments = cx.spawn(async move |this, cx| {
            // Without an answer, there's nothing to warn about.
            let problems = check.await.unwrap_or_default();
            let _ = this.update(cx, |this, cx| {
                this.argument_problems = problems;
                cx.notify();
            });
        });
    }

    /// What's wrong with the arguments, if anything is.
    fn argument_problem(&self, cx: &App) -> Option<String> {
        let texts = texts(cx);
        let problems: Vec<_> = self
            .argument_problems
            .iter()
            .map(|problem| match problem {
                ArgumentProblem::NoDash(text) => (texts.settings.argument_no_dash)(text),
                ArgumentProblem::TooMuchMemory {
                    wanted_mb,
                    total_mb,
                } => {
                    let size =
                        |megabytes: u64| texts.gigabytes(megabytes.try_into().unwrap_or(u32::MAX));
                    (texts.settings.argument_memory)(&size(*wanted_mb), &size(*total_mb))
                }
                ArgumentProblem::FromJava {
                    major_version,
                    message,
                    stops: true,
                } => (texts.settings.argument_refused)(*major_version, message),
                ArgumentProblem::FromJava {
                    major_version,
                    message,
                    stops: false,
                } => (texts.settings.argument_ignored)(*major_version, message),
            })
            .collect();
        (!problems.is_empty()).then(|| problems.join("\n"))
    }

    /// Makes this the form of the instance `id`, and loads what Forb chose for it.
    pub(crate) fn load_opinions(
        &mut self,
        id: &InstanceId,
        version_id: &str,
        cx: &mut Context<Self>,
    ) {
        self.instance = Some(id.clone());
        self.check_arguments(cx);
        let (forb, id) = (Store::forb(cx), id.clone());
        let version_id = version_id.to_owned();
        let found = async move {
            let opinions = forb.opinions(&id).await.ok();
            let driver = KosmicKrisp::for_version(&version_id);
            (opinions, driver.map(|it| it.version))
        };
        ui::run(cx, found, |this, (opinions, driver), _| {
            this.opinions = opinions;
            this.kosmickrisp = driver;
        })
        .detach();
    }

    /// Looks for the Javas on this computer, once.
    fn find_javas(&mut self, cx: &mut Context<Self>) {
        if self.javas.is_some() {
            return;
        }
        self.javas = Some(Vec::new());
        let forb = Store::forb(cx);
        let found = async move { forb.find_javas().await.unwrap_or_default() };
        ui::run(cx, found, |this, found, _| this.javas = Some(found)).detach();
    }

    /// The arguments that were typed, one for each line.
    pub(super) fn argument_lines(&self, cx: &App) -> Vec<String> {
        let text = self.arguments.read(cx).value();
        let lines = text.lines().map(str::trim);
        lines.filter(|it| !it.is_empty()).map(Into::into).collect()
    }

    /// The memory of the game, automatic or chosen.
    pub(super) fn memory(&self, cx: &mut Context<Self>) -> Div {
        let texts = texts(cx);
        let own = self.settings.memory_mb;
        let inherited = self.global.as_ref().and_then(|it| it.memory_mb);
        let hint = match (own, inherited, &self.global) {
            (Some(megabytes), ..) => texts.gigabytes(megabytes),
            (None, Some(megabytes), _) => (texts.common.as_everywhere)(&texts.gigabytes(megabytes)),
            (None, None, _) => match &self.opinions {
                Some(it) => {
                    (texts.settings.memory_for_mods)(&texts.gigabytes(it.memory_mb), it.mods)
                }
                None => texts.common.memory_automatic.into(),
            },
        };

        let choose = ui::on_choice(cx, |this: &mut Self, own: bool, _, cx| {
            let shown = this.memory.read(cx).value().end() as u32;
            this.settings.memory_mb = own.then_some(shown);
            this.changed(cx);
        });
        let choices = widgets::automatic_or_own("own-memory", own.is_some(), choose, cx);
        let line = widgets::setting(texts.common.memory, Some(hint), choices, cx);
        if own.is_none() {
            return line;
        }
        div()
            .border_t_1()
            .border_color(look(cx).hairline)
            .child(line.border_t_0())
            .child(widgets::memory_slider(&self.memory, cx))
    }

    /// The arguments for Java, automatic or chosen.
    pub(super) fn arguments(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let texts = texts(cx);
        let own = self.settings.java_arguments.is_some();
        let inherited = self
            .global
            .as_ref()
            .and_then(|it| it.java_arguments.as_ref());
        let hint = match inherited {
            _ if own => texts.settings.arguments_own.into(),
            Some(arguments) => (texts.common.as_everywhere)(&arguments.join(" ")),
            None => match &self.opinions {
                Some(it) => (texts.settings.arguments_chosen)(&it.java_arguments.join(" ")),
                None => texts.settings.arguments_automatic.into(),
            },
        };

        let choose = Switch::new("own-arguments")
            .checked(own)
            .label(self.own_label(cx))
            .on_change(cx.listener(|this, own: &bool, _, cx| {
                this.settings.java_arguments = own.then(|| this.argument_lines(cx));
                this.check_arguments(cx);
                this.changed(cx);
            }));
        if !own {
            return widgets::setting(texts.settings.java_arguments, Some(hint), choose, cx);
        }
        with_text(
            widgets::setting(texts.settings.java_arguments, Some(hint), choose, cx),
            &self.arguments,
            self.argument_problem(cx),
            cx,
        )
    }

    /// Which Java runs the game.
    pub(super) fn java(&self, cx: &mut Context<Self>) -> Div {
        let texts = texts(cx);
        let own = match &self.settings.java {
            None => JavaKind::Forbs,
            Some(JavaChoice::From(vendor)) => JavaKind::From(*vendor),
            Some(JavaChoice::Own(_)) => JavaKind::Own,
        };
        let vendors = JavaVendor::ALL.map(|vendor| {
            let name = match vendor {
                JavaVendor::Mojang => "Mojang",
                JavaVendor::Azul => "Azul",
                JavaVendor::Adoptium => "Adoptium",
            };
            (JavaKind::From(vendor), name.into())
        });
        let kinds = iter::once((JavaKind::Forbs, texts.common.automatic.into()))
            .chain(vendors)
            .chain([(JavaKind::Own, texts.common.own_java.into())]);
        let choose = ui::on_choice(cx, |this: &mut Self, kind, _, cx| {
            this.find_javas(cx);
            this.settings.java = match kind {
                JavaKind::Forbs => None,
                JavaKind::From(vendor) => Some(JavaChoice::From(vendor)),
                JavaKind::Own => match &this.settings.java {
                    Some(JavaChoice::Own(path)) => Some(JavaChoice::Own(path.clone())),
                    _ => Some(JavaChoice::Own(PathBuf::new())),
                },
            };
            if !this.lacks_java() {
                this.check_arguments(cx);
                this.changed(cx);
            }
        });
        let hint = self.java_hint(own, texts);
        let choices = widgets::choices("java", kinds, own, choose, cx);
        let line = widgets::setting(texts.common.version, hint, choices, cx);
        let Some(JavaChoice::Own(path)) = &self.settings.java else {
            return line;
        };

        let shown = if path.as_os_str().is_empty() {
            texts.settings.choose_java.to_owned()
        } else {
            forb_texts::short_path(path)
        };
        div()
            .border_t_1()
            .border_color(look(cx).hairline)
            .child(line.border_t_0())
            .child(
                widgets::row(cx)
                    .pb(px(14.))
                    .gap(px(12.))
                    .child(div().flex_1().min_w_0().truncate().child(full_text(shown)))
                    .child(self.own_java_button(cx)),
            )
    }

    /// Why Forb chose which Java, or where a chosen one comes from.
    fn java_hint(&self, kind: JavaKind, texts: &Texts) -> Option<String> {
        match (kind, &self.opinions) {
            (JavaKind::Forbs, Some(it)) => Some(match it.java_reason {
                JavaReason::Mojang => (texts.settings.java_mojang)(it.java),
                JavaReason::Newer => (texts.settings.java_newer)(it.java),
            }),
            (JavaKind::From(_), _) => Some(texts.settings.java_downloaded.into()),
            _ => None,
        }
    }

    /// The menu with the Javas on this computer, which also takes another file.
    fn own_java_button(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let texts = texts(cx);
        let (view, javas) = (cx.weak_entity(), self.javas.clone().unwrap_or_default());
        Button::new("own-java")
            .small()
            .label(texts.settings.choose)
            .dropdown_caret(true)
            .on_click(cx.listener(|this, _, _, cx| this.find_javas(cx)))
            .dropdown_menu(move |menu, _, _| {
                let menu =
                    javas
                        .iter()
                        .fold(menu.max_h(px(360.)).scrollable(true), |menu, java| {
                            let (view, path) = (view.clone(), java.path.clone());
                            let slow = if java.native { "" } else { " · Rosetta" };
                            let (name, vendor) = (texts.common.java, &java.vendor);
                            let label = format!("{name} {} · {vendor}{slow}", java.version);
                            menu.item(ui::item(label, move |_, cx| {
                                let _ = view.update(cx, |this, cx| this.use_java(path.clone(), cx));
                            }))
                        });
                let view = view.clone();
                menu.separator()
                    .item(ui::item(texts.settings.other_file, move |_, cx| {
                        let _ = view.update(cx, |this, cx| this.choose_java(cx));
                    }))
            })
    }

    /// Whether the player wants an own Java, but didn't choose which.
    pub(super) fn lacks_java(&self) -> bool {
        self.settings.java == Some(JavaChoice::Own(PathBuf::new()))
    }

    /// Uses the Java at `path`.
    fn use_java(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.settings.java = Some(JavaChoice::Own(path));
        self.check_arguments(cx);
        self.changed(cx);
    }

    /// Lets the player choose a Java, and uses it if it runs.
    fn choose_java(&self, cx: &mut Context<Self>) {
        ui::choose_one(Wanted::FileOrFolder, cx, |_, path, cx| {
            let forb = Store::forb(cx);
            let java = async move { forb.look_at_java(&path).await };
            ui::run(cx, java, |this, java, cx| match java {
                Ok(java) => this.use_java(java.path, cx),
                Err(error) => ui::show_problem(error, cx),
            })
            .detach();
        });
    }
}
