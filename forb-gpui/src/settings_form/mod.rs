//! The form with a game's settings, for every instance or for one.

mod java;
mod sandbox;
mod start;

use std::mem;

use forb_core::{
    ArgumentProblem, FoundJava, GameSettings, GameSwitch, InstanceId, Opinions, StartIn,
    can_sandbox, can_show_on_discord, total_memory_mb,
};
use gpui_kit::{
    component::{
        ActiveTheme,
        input::{InputEvent, InputState, Textarea, TextareaState},
        slider::{SliderEvent, SliderState},
        switch::Switch,
    },
    *,
};

use crate::{sections::Sections, texts::texts, theme::look, ui, widgets};
pub(crate) use java::DEFAULT_MEMORY;
use java::{ASSUMED_MEMORY, LEAST_MEMORY, MEMORY_STEP};
use start::PlaceKind;

/// The settings of a game for every instance or for one, emitted after each change.
pub(crate) struct SettingsForm {
    /// What the instance gets for everything it doesn't set, or `None` for every
    /// instance's.
    global: Option<GameSettings>,
    /// What the form shows, without the lines that make no sense.
    settings: GameSettings,
    /// What the form was made with or told last.
    told: GameSettings,
    memory: Entity<SliderState>,
    arguments: Entity<TextareaState>,
    /// What Java thinks about `arguments`.
    argument_problems: Vec<ArgumentProblem>,
    /// A new check takes the place of the one before.
    checking_arguments: Task<()>,
    variables: Entity<TextareaState>,
    /// The first line of `variables` that isn't a variable.
    bad_variable: Option<String>,
    width: Entity<InputState>,
    height: Entity<InputState>,
    before: Entity<InputState>,
    wrapper: Entity<InputState>,
    after: Entity<InputState>,
    /// The folder of a world or the address of a server.
    place: Entity<InputState>,
    /// Which one `place` is.
    place_kind: PlaceKind,
    /// The Javas on this computer, or `None` until they were found.
    javas: Option<Vec<FoundJava>>,
    /// Whose settings these are, or `None` for every instance.
    instance: Option<InstanceId>,
    /// What Forb chose for the instance.
    opinions: Option<Opinions>,
    /// The version of the installed KosmicKrisp, if the instance can use it.
    kosmickrisp: Option<String>,
    sections: Sections,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<GameSettings> for SettingsForm {}

/// A slider up to all the memory of this computer, starting at `megabytes`.
pub(crate) fn memory_slider(megabytes: u32, cx: &mut App) -> Entity<SliderState> {
    let total = total_memory_mb().unwrap_or(ASSUMED_MEMORY) as f32;
    cx.new(|_| {
        SliderState::new()
            .min(LEAST_MEMORY)
            .max(total.max(LEAST_MEMORY * 2.))
            .step(MEMORY_STEP)
            .default_value(megabytes as f32)
    })
}

impl SettingsForm {
    /// A form with `settings`, where `global` are those for every instance if it's about one.
    pub(crate) fn new(
        settings: GameSettings,
        global: Option<GameSettings>,
        sections: Sections,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let inherited = global.as_ref().and_then(|global| global.memory_mb);
        let megabytes = settings.memory_mb.or(inherited).unwrap_or(DEFAULT_MEMORY);
        let memory = memory_slider(megabytes, cx);
        let argument_lines = settings
            .java_arguments
            .iter()
            .flatten()
            .cloned()
            .collect::<Vec<_>>()
            .join("\n");
        let arguments = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder("-XX:+UseZGC")
                .default_value(argument_lines)
        });
        let variable_lines: Vec<_> = settings
            .environment
            .iter()
            .map(|(name, value)| format!("{name}={value}"))
            .collect();
        let variables = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder("NAME=value")
                .default_value(variable_lines.join("\n"))
        });

        let size = settings.window.size;
        let number = |it: Option<u32>| it.map(|it| it.to_string()).unwrap_or_default();
        let width = ui::line(number(size.map(|it| it.0)), "854", window, cx);
        let height = ui::line(number(size.map(|it| it.1)), "480", window, cx);
        let commands = settings.commands.clone();
        let before = ui::line(commands.before.unwrap_or_default(), "", window, cx);
        let wrapper_command = commands.wrapper.unwrap_or_default();
        let wrapper = ui::line(
            wrapper_command,
            (texts(cx).settings.example)("nice -n 5"),
            window,
            cx,
        );
        let after = ui::line(commands.after.unwrap_or_default(), "", window, cx);
        let (place_kind, place) = match &settings.start_in {
            Some(StartIn::World(world)) => (PlaceKind::World, world.clone()),
            Some(StartIn::Server(server)) => (PlaceKind::Server, server.clone()),
            None => (PlaceKind::Menu, String::new()),
        };
        let place = ui::line(place, "", window, cx);
        let mut form = Self {
            global,
            told: settings.clone(),
            settings,
            memory,
            arguments,
            argument_problems: Vec::new(),
            checking_arguments: Task::ready(()),
            variables,
            bad_variable: None,
            width,
            height,
            before,
            wrapper,
            after,
            place,
            place_kind,
            javas: None,
            instance: None,
            opinions: None,
            kosmickrisp: None,
            sections,
            _subscriptions: Vec::new(),
        };
        form.watch(cx);
        form.check_arguments(cx);
        form
    }

    /// Reads every field when the player changes it.
    fn watch(&mut self, cx: &mut Context<Self>) {
        type Read = fn(&mut SettingsForm, &mut Context<SettingsForm>);
        let lines: [(&Entity<InputState>, Read); 6] = [
            (&self.width, |this, cx| this.read_size(cx)),
            (&self.height, |this, cx| this.read_size(cx)),
            (&self.before, |this, cx| this.read_commands(cx)),
            (&self.wrapper, |this, cx| this.read_commands(cx)),
            (&self.after, |this, cx| this.read_commands(cx)),
            (&self.place, |this, cx| this.read_place(cx)),
        ];
        let areas: [(&Entity<TextareaState>, Read); 2] = [
            (&self.arguments, |this, cx| {
                this.settings.java_arguments = Some(this.argument_lines(cx));
                this.check_arguments(cx);
            }),
            (&self.variables, |this, cx| this.read_variables(cx)),
        ];
        let memory = cx.subscribe(&self.memory, |this, _, event, cx| {
            if let SliderEvent::Change(value) = event {
                this.settings.memory_mb = Some(value.end() as u32);
                this.changed(cx);
            }
        });
        let lines = lines.map(|(line, read)| {
            cx.subscribe(line, move |this, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    read(this, cx);
                    this.changed(cx);
                }
            })
        });
        let areas = areas.map(|(area, read)| {
            cx.subscribe(area, move |this, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    read(this, cx);
                    this.changed(cx);
                }
            })
        });
        self._subscriptions = lines.into_iter().chain(areas).chain([memory]).collect();
    }

    /// The settings that others were told about last.
    pub(crate) fn told(&self) -> &GameSettings {
        &self.told
    }

    /// Whether games run in the sandbox with these settings.
    pub(crate) fn is_sandboxed(&self) -> bool {
        let global = self.global.as_ref();
        can_sandbox() && self.settings.is_on(GameSwitch::Sandbox, global)
    }

    /// The names of the sections in the form.
    pub(crate) fn section_names(&self, cx: &App) -> Vec<&'static str> {
        let texts = texts(cx);
        let mut names = vec![texts.common.java, texts.settings.graphics];
        if self.global.is_some() {
            names.push(texts.settings.start_part);
            names.extend(can_sandbox().then_some(texts.settings.safety));
        }
        names.push(texts.settings.more_settings);
        names
    }

    /// Tells everyone about the settings, with the last Java while its own one isn't chosen.
    fn changed(&mut self, cx: &mut Context<Self>) {
        let java = mem::replace(&mut self.told, self.settings.clone()).java;
        if self.lacks_java() {
            self.told.java = java;
        }
        cx.emit(self.told.clone());
        cx.notify();
    }

    /// A setting that's on or off.
    fn switch(
        &self,
        id: &'static str,
        name: &'static str,
        hint: Option<&'static str>,
        which: GameSwitch,
        cx: &mut Context<Self>,
    ) -> Div {
        let switch = Switch::new(id)
            .checked(self.settings.is_on(which, self.global.as_ref()))
            .accessibility_label(name)
            .on_change(cx.listener(move |this, on: &bool, _, cx| {
                this.settings.switch(which, *on, this.global.as_ref());
                this.changed(cx);
            }));
        widgets::setting(name, hint.map(Into::into), switch, cx)
    }

    /// The name of the choice that isn't automatic.
    fn own_label(&self, cx: &App) -> &'static str {
        if self.global.is_some() {
            texts(cx).settings.only_this_instance
        } else {
            texts(cx).settings.set_myself
        }
    }
}

impl Render for SettingsForm {
    /// Draws every section of the form.
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // It's too easy to forget that it's off everywhere.
        let sandbox = can_sandbox() && self.global.is_some();
        let is_instance = self.global.is_some();
        let texts = texts(cx);
        let warnings = self.switch(
            "java-warnings",
            texts.settings.warnings,
            Some(texts.settings.warnings_hint),
            GameSwitch::Warnings,
            cx,
        );
        let memory_warning = self.switch(
            "memory-warning",
            texts.settings.memory_warning,
            Some(texts.settings.memory_warning_hint),
            GameSwitch::MemoryWarning,
            cx,
        );
        let fullscreen = self.switch(
            "fullscreen",
            texts.settings.fullscreen,
            None,
            GameSwitch::Fullscreen,
            cx,
        );
        let battery = self.switch(
            "save-battery",
            texts.settings.save_battery,
            Some(texts.settings.save_battery_hint),
            GameSwitch::Battery,
            cx,
        );
        let discord = can_show_on_discord().then(|| {
            self.switch(
                "discord",
                texts.settings.discord,
                Some(texts.settings.discord_hint),
                GameSwitch::Discord,
                cx,
            )
        });
        let kosmickrisp = self.kosmickrisp.is_some().then(|| {
            self.switch(
                "kosmickrisp",
                "KosmicKrisp",
                Some(texts.settings.kosmickrisp_hint),
                GameSwitch::KosmicKrisp,
                cx,
            )
        });
        let more = div()
            .child(self.arguments(cx))
            .child(self.variables(cx))
            .child(self.commands(cx))
            .child(self.libraries(cx))
            .children(discord)
            .child(warnings)
            .child(memory_warning);
        let java = [self.memory(cx), self.java(cx)];
        let graphics = [self.window(cx), fullscreen, battery];
        let graphics = graphics.into_iter().chain(kosmickrisp);
        let sections = &self.sections;
        let start =
            is_instance.then(|| sections.section(texts.settings.start_part, [self.start_in(cx)]));
        let safety = sandbox.then(|| sections.section(texts.settings.safety, [self.sandbox(cx)]));
        div()
            .flex()
            .flex_col()
            .gap(px(26.))
            .child(sections.section(texts.common.java, java))
            .child(sections.section(texts.settings.graphics, graphics))
            .children(start)
            .children(safety)
            .child(sections.section(texts.settings.more_settings, [more]))
    }
}

/// A setting with a box for text below it, always left to right like code.
fn with_text(
    setting: Div,
    state: &Entity<TextareaState>,
    problem: Option<String>,
    cx: &App,
) -> Div {
    let look = look(cx);
    div()
        .border_t_1()
        .border_color(look.hairline)
        .child(setting.border_t_0())
        .child(
            div()
                .pb(px(16.))
                .text_left()
                .font_family(cx.theme().mono_font_family.clone())
                .child(Textarea::new(state).h(px(92.))),
        )
        .children(problem.map(|problem| {
            let lines: Vec<_> = problem
                .lines()
                .map(|it| widgets::paragraph(it.to_owned(), cx))
                .collect();
            div().pb(px(16.)).text_color(look.coral).children(lines)
        }))
}
