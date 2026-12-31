//! What happens in Forb's core, in the player's language.

use std::{io::ErrorKind, iter};

use forb_core::{
    CrashReason, Flower, ForbError, Frame, GameEnd, Instance, LibrarySort, ModSort, NetworkError,
    Preset, ProjectKind, ScreenshotSort, SettingsProblem, SharedPart, ShownMods, SignInError, Task,
    TaskKind, TaskPartKind, TaskPhase,
};

use crate::{Texts, host_of};

/// The last part of a path.
fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

impl Texts {
    /// Why a game crashed, as far as Forb can tell.
    pub fn crash_of(&self, end: &GameEnd) -> String {
        match (&end.crash, end.exit_code) {
            (Some(reason), _) => self.crash(reason),
            (None, Some(code)) => (self.errors.crashed)(code),
            (None, None) => self.errors.killed.into(),
        }
    }

    /// What went wrong and what helps, in the player's language.
    pub fn error(&self, error: &ForbError) -> String {
        match error {
            ForbError::Network(error) => self.network_error(error),
            ForbError::ProviderDown { .. } | ForbError::ProviderUnreachable { .. } => {
                self.errors.error_server_down.into()
            }
            ForbError::AlreadyRunning => self.errors.error_already_running.into(),
            ForbError::InstanceInUse(_) => self.errors.error_in_use.into(),
            ForbError::InvalidName(name) => (self.errors.error_name)(name),
            ForbError::InvalidSettings {
                path,
                line,
                problem,
            } => (self.errors.error_settings)(path, *line, &self.settings_problem(problem)),
            ForbError::UnsupportedVersion(version) => {
                (self.errors.error_unsupported_version)(version)
            }
            ForbError::NoServer(version) => (self.errors.error_no_server)(version),
            ForbError::UnknownVersion(version) => (self.errors.error_unknown_version)(version),
            ForbError::JavaUnavailable { major_version } => {
                (self.errors.error_no_java)(*major_version)
            }
            // The names in Forb's store say nothing to the player.
            ForbError::HashMismatch { path, .. } | ForbError::InvalidContent { path, .. } => {
                match path.split(['/', '\\']).any(|it| it == "store") {
                    true => self.errors.error_damaged_download.into(),
                    false => (self.errors.error_damaged)(path),
                }
            }
            ForbError::Io(error) if error.kind() == ErrorKind::PermissionDenied => {
                self.errors.error_no_permission.into()
            }
            ForbError::Io(error) if error.kind() == ErrorKind::StorageFull => {
                self.errors.error_disk_full.into()
            }
            ForbError::OwnFolder => self.errors.error_own_folder.into(),
            ForbError::Json(_) => self.errors.error_unreadable.into(),
            ForbError::RepeatedInstance(_) => self.errors.error_repeated.into(),
            ForbError::BrokenLoader { loader, reason } => {
                (self.errors.error_loader)(&loader.to_string(), reason)
            }
            ForbError::NoBubblewrap => self.errors.error_no_bubblewrap.into(),
            ForbError::Sandbox(reason) => (self.errors.error_sandbox)(reason),
            ForbError::OffLimits(path) => (self.errors.error_off_limits)(path),
            ForbError::NothingFits(project) => (self.errors.error_nothing_fits)(project),
            ForbError::NoCurseForgeKey => self.errors.error_no_curseforge_key.into(),
            ForbError::WrongCurseForgeKey => self.errors.error_wrong_curseforge_key.into(),
            ForbError::BrokenPack(reason) => (self.errors.error_pack)(reason),
            ForbError::BrokenTheme(reason) => (self.errors.error_theme)(reason),
            ForbError::UnsupportedLoader(loader) => (self.common.import_no_loader)(loader),
            ForbError::SignIn(error) => self.sign_in_error(error),
            ForbError::NotSignedIn => self.errors.error_not_signed_in.into(),
            ForbError::Keychain(details) => (self.errors.error_keychain)(details),
            ForbError::WrongJava { found, wanted } => {
                (self.errors.error_wrong_java)(*found, *wanted)
            }
            ForbError::LowMemory { free } => (self.errors.error_low_memory)(&self.file_size(*free)),
            ForbError::SomeNotAdded(names) => (self.errors.error_not_added)(&names.join(", ")),
            ForbError::FileFailed {
                name, is_damaged, ..
            } => match is_damaged {
                true => (self.errors.error_file_damaged)(name),
                false => (self.errors.error_file_refused)(name),
            },
            ForbError::RunsAsCopy => self.errors.error_runs_as_copy.into(),
            ForbError::SessionEnded { name, .. } => (self.errors.error_session_ended)(name),
            ForbError::CommandFailed { command, reason } => {
                (self.errors.error_command)(command, reason)
            }
            ForbError::BrokenJava { path, reason } => (self.errors.error_broken_java)(path, reason),
            ForbError::NotAPicture(name) => (self.errors.error_no_picture)(file_name(name)),
            ForbError::NotAProject(link) => (self.errors.error_no_project)(link),
            ForbError::UnknownFile(name) => (self.errors.error_unknown_file)(file_name(name)),
            ForbError::NameTaken(name) => (self.errors.error_name_taken)(name),
            ForbError::UploadRefused(reason) => (self.errors.error_upload)(reason),
            ForbError::NoAnswer { address, .. } => (self.errors.error_no_answer)(address),
            ForbError::NoLoader => self.errors.error_no_loader.into(),
            ForbError::NoWorld => self.errors.error_no_world.into(),
            ForbError::PackDoesntFit { version_id, loader } => {
                let loader = loader.map(|it| format!(" ({it})")).unwrap_or_default();
                (self.errors.error_pack_version)(version_id, &loader)
            }
            ForbError::NoModpack => self.errors.error_no_modpack.into(),
            ForbError::TooManyChanges => self.errors.error_too_many_changes.into(),
            ForbError::MinecraftRefused(message) => (self.errors.error_minecraft_refused)(message),
            ForbError::NoSkin => self.errors.error_no_skin.into(),
            ForbError::StaysInTrash(name) => (self.errors.error_in_trash)(name),
            ForbError::NoSettingsFile => self.errors.error_no_settings_file.into(),
            ForbError::UnknownPreset(name) => (self.errors.error_no_preset)(name),
            ForbError::Busy => self.errors.error_busy.into(),
            ForbError::NoDataFolder(path) => (self.errors.error_no_data)(path),
            ForbError::ServerFailed(log) => (self.errors.error_server_failed)(log),
            ForbError::Malware { file, name, .. } => (self.errors.error_malware)(file, name),
            ForbError::BadSignature(reason) => (self.errors.error_signature)(reason),
            ForbError::NoOptions => self.errors.error_no_options.into(),
            ForbError::SearchRunning => self.errors.error_search_running.into(),
            ForbError::NoModsToSearch => self.errors.error_no_mods_on.into(),
            ForbError::NotACollection(link) => (self.errors.error_no_collection)(link),
            ForbError::EmptyKit => self.errors.error_empty_kit.into(),
            ForbError::SomeDontFit(names) => (self.errors.error_kit_doesnt_fit)(&names.join(", ")),
            ForbError::BrokenUpdate(reason) => (self.errors.error_forb_update)(reason),
            // Rare enough that the details help more than a translation.
            error => (self.errors.error_other)(&error.to_string()),
        }
    }

    /// Says why a game crashed.
    pub fn crash(&self, reason: &CrashReason) -> String {
        match reason {
            CrashReason::OutOfMemory => self.errors.crash_memory.into(),
            CrashReason::Library(name) => (self.errors.crash_library)(name),
            CrashReason::OldJava(by) => (self.errors.crash_old_java)(&by.name),
            CrashReason::Needs {
                by,
                what,
                is_there: false,
            } => (self.errors.crash_missing)(&by.name, what),
            CrashReason::Needs { by, what, .. } => {
                (self.errors.crash_other_version)(&by.name, what)
            }
            CrashReason::Clash(first, second) => {
                (self.errors.crash_clash)(&first.name, &second.name)
            }
            CrashReason::OtherMinecraft(by) => (self.errors.crash_other_minecraft)(&by.name),
            CrashReason::Mod(found) => (self.errors.crash_mod)(&found.name),
            CrashReason::Said(message) => (self.errors.crash_said)(message),
        }
    }

    /// "Downloading Minecraft 26.4.1".
    pub fn task(&self, task: &Task) -> String {
        let what = match &task.kind {
            TaskKind::PrepareVersion {
                loader: Some(loader),
                ..
            } => loader.to_string(),
            TaskKind::PrepareVersion { version_id, .. } => self.game_version(version_id),
            TaskKind::InstallProject { name } => name.clone(),
            TaskKind::InstallJava { major_version } => {
                format!("{} {major_version}", self.common.java)
            }
            TaskKind::UpdateMods { count, .. } => (self.common.updates)(*count),
            TaskKind::Export { name } => format!("{}: {name}", self.common.export),
        };
        match task.phase {
            TaskPhase::Starting => (self.tasks.preparing_version)(&what),
            TaskPhase::Checking => (self.tasks.checking_version)(&what),
            TaskPhase::Downloading => (self.tasks.downloading_version)(&what),
            TaskPhase::Installing => (self.tasks.setting_up)(&what),
        }
    }

    /// What a group of files in a task is called.
    pub fn task_part(&self, part: TaskPartKind) -> &'static str {
        match part {
            TaskPartKind::ClientJar => self.tasks.part_client,
            TaskPartKind::Libraries => self.tasks.part_libraries,
            TaskPartKind::Assets => self.tasks.part_assets,
            TaskPartKind::Java => self.tasks.part_java,
            TaskPartKind::Loader => self.tasks.part_loader,
            TaskPartKind::Content => self.tasks.part_content,
        }
    }

    /// "12.3 MB/s" and "2 min left", once they're known.
    pub fn speed(&self, task: &Task) -> Vec<String> {
        let Some(speed) = task.bytes_per_second else {
            return Vec::new();
        };
        if speed == 0 {
            return vec![self.tasks.waiting_for_server.into()];
        }
        let left = task.time_left.map(self.tasks.time_left);
        let speed = format!("{}/s", self.megabytes(speed));
        iter::once(speed).chain(left).collect()
    }

    /// "Installing 42%".
    pub fn progress(&self, phase: TaskPhase, fraction: Option<f64>) -> String {
        let percent = fraction.map(|it| (it * 100.) as u32);
        match (phase, percent) {
            (TaskPhase::Downloading | TaskPhase::Installing, Some(percent)) => {
                (self.common.installing)(percent)
            }
            (TaskPhase::Checking, Some(percent)) => (self.tasks.checking)(percent),
            _ => self.common.starting.into(),
        }
    }

    /// "Played 3 h ago".
    pub fn last_played(&self, instance: &Instance) -> String {
        match instance.last_played {
            // The future counts as now.
            Some(time) => (self.common.played_ago)(time.elapsed().unwrap_or_default()),
            None => self.common.not_played.into(),
        }
    }

    /// What goes wrong with other versions in the same preset.
    pub fn preset_conflict(&self, preset: &Preset, instances: &[Instance]) -> Option<String> {
        let conflicts = preset.conflicts(instances);
        let instances = &conflicts.first()?.instances;
        let versions = instances
            .iter()
            .map(|it| format!("{} ({})", it.name, it.version_id));
        let versions: Vec<_> = versions.collect();
        let parts: Vec<_> = conflicts
            .iter()
            .map(|it| self.shared_part(it.part))
            .collect();
        Some((self.common.share_conflict)(
            &parts.join(", "),
            &versions.join(", "),
        ))
    }

    /// What a preset can share.
    pub fn shared_part(&self, part: SharedPart) -> &'static str {
        match part {
            SharedPart::Options => self.common.options,
            SharedPart::Servers => self.common.servers,
            SharedPart::ResourcePacks => self.common.resource_packs,
            SharedPart::Shaders => self.common.shaders,
            SharedPart::Worlds => self.common.worlds,
            SharedPart::ModSettings => self.common.mod_configs,
        }
    }

    /// The plural of a kind of project.
    pub fn project_kinds(&self, kind: ProjectKind) -> &'static str {
        match kind {
            ProjectKind::Mod => self.common.mods,
            ProjectKind::Modpack => self.common.modpacks,
            ProjectKind::ResourcePack => self.common.resource_packs,
            ProjectKind::Shader => self.common.shaders,
            ProjectKind::DataPack => self.common.data_packs,
        }
    }

    /// The name of an order of mods.
    pub fn mod_sort(&self, sort: ModSort) -> &'static str {
        match sort {
            ModSort::Updates => self.files.sort_updates,
            ModSort::Name => self.common.name,
            ModSort::Changed => self.files.sort_changed,
            ModSort::Size => self.files.sort_size,
            ModSort::Problems => self.files.sort_problems,
        }
    }

    /// The name of a filter for mods.
    pub fn shown_mods(&self, shown: ShownMods) -> &'static str {
        match shown {
            ShownMods::All => self.files.all_mods,
            ShownMods::Own => self.files.own_mods,
            ShownMods::Packs => self.files.pack_mods,
        }
    }

    /// The name of an order of the library.
    pub fn library_sort(&self, sort: LibrarySort) -> &'static str {
        match sort {
            LibrarySort::LastPlayed => self.common.sort_played,
            LibrarySort::Name => self.common.sort_name,
            LibrarySort::Playtime => self.common.playtime,
            LibrarySort::Version => self.common.version,
        }
    }

    /// The name of an order of screenshots.
    pub fn screenshot_sort(&self, sort: ScreenshotSort) -> &'static str {
        match sort {
            ScreenshotSort::Newest => self.common.sort_newest,
            ScreenshotSort::Oldest => self.common.sort_oldest,
            ScreenshotSort::Name => self.common.sort_name,
        }
    }

    /// The name of a frame's colour.
    pub fn frame_color(&self, frame: Frame) -> &'static str {
        match frame {
            Frame::Pink => self.common.color_pink,
            Frame::Green => self.common.color_green,
            Frame::Violet => self.common.color_violet,
            Frame::Yellow => self.common.color_yellow,
            Frame::Blue => self.common.color_blue,
            Frame::Mint => self.common.color_mint,
            Frame::Lime => self.common.color_lime,
            Frame::Peach => self.common.color_peach,
        }
    }

    /// The name of a flower's colour.
    pub fn flower_color(&self, flower: Flower) -> &'static str {
        match flower {
            Flower::Pink => self.common.color_pink,
            Flower::Yellow => self.common.color_yellow,
            Flower::Violet => self.common.color_violet,
            Flower::Orange => self.common.color_orange,
            Flower::Blue => self.common.color_blue,
            Flower::Rose => self.common.color_rose,
            Flower::White => self.common.color_white,
        }
    }

    /// Why a sign-in failed.
    fn sign_in_error(&self, error: &SignInError) -> String {
        match error {
            SignInError::Declined => self.errors.sign_in_declined.into(),
            SignInError::CodeExpired => self.errors.sign_in_code_expired.into(),
            SignInError::SignInAgain => self.errors.sign_in_again.into(),
            SignInError::AppRefused(details) => (self.errors.sign_in_app_refused)(details),
            SignInError::NoXboxProfile => self.errors.sign_in_no_xbox.into(),
            SignInError::XboxUnavailable => self.errors.sign_in_xbox_unavailable.into(),
            SignInError::AgeCheckNeeded => self.errors.sign_in_age_check.into(),
            SignInError::FamilyNeeded => self.errors.sign_in_family.into(),
            SignInError::XboxBanned => self.errors.sign_in_banned.into(),
            SignInError::XboxTermsNeeded => self.errors.sign_in_terms.into(),
            SignInError::NoMinecraft => self.errors.sign_in_no_minecraft.into(),
            SignInError::NoPlayerName => self.errors.sign_in_no_name.into(),
            SignInError::UnexpectedAnswer { status, .. } if *status >= 500 => {
                self.errors.error_server_down.into()
            }
            error => (self.errors.error_other)(&error.to_string()),
        }
    }

    /// What's wrong with the connection.
    fn network_error(&self, error: &NetworkError) -> String {
        match error {
            NetworkError::HostNotFound { .. }
            | NetworkError::ConnectionFailed { .. }
            | NetworkError::ConnectionReset { .. }
            | NetworkError::Timeout { .. } => self.errors.error_offline.into(),
            NetworkError::RateLimited { .. } => self.errors.error_server_down.into(),
            NetworkError::BadStatus { status, .. } if *status >= 500 => {
                self.errors.error_server_down.into()
            }
            NetworkError::BadStatus { origin, status } => {
                (self.errors.error_refused)(&host_of(origin), *status)
            }
            error => (self.errors.error_other)(&error.to_string()),
        }
    }

    /// What's wrong in a file with settings.
    fn settings_problem(&self, problem: &SettingsProblem) -> String {
        match problem {
            SettingsProblem::TooNew(_) => self.errors.settings_too_new.into(),
            SettingsProblem::Missing(name) => (self.errors.settings_missing)(name),
            SettingsProblem::Unknown(name) => (self.errors.settings_unknown)(name),
            SettingsProblem::Repeated(name) => (self.errors.settings_repeated)(name),
            SettingsProblem::NeedsQuotes(name) => (self.errors.settings_quotes)(name),
            SettingsProblem::WrongValue(name) => (self.errors.settings_wrong)(name),
            SettingsProblem::SecondLoader(_) => self.errors.settings_second_loader.into(),
            SettingsProblem::Syntax(details) => details.clone(),
        }
    }
}
