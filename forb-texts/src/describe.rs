//! What happens in Forb's core, in the player's language.

use std::{io::ErrorKind, iter};

use forb_core::{
    CrashReason, Flower, ForbError, Frame, GameEnd, Instance, LibrarySort, ModSort, NetworkError,
    Preset, ProjectKind, ScreenshotSort, SettingsProblem, SharedPart, ShownMods, SignInError, Task,
    TaskKind, TaskPartKind, TaskPhase,
};

use crate::Texts;

/// The last part of a path.
fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

impl Texts {
    /// Why a game crashed, as far as Forb can tell.
    pub fn crash_of(&self, end: &GameEnd) -> String {
        match (&end.crash, end.exit_code) {
            (Some(reason), _) => self.crash(reason),
            (None, Some(code)) => (self.crashed)(code),
            (None, None) => self.killed.into(),
        }
    }

    /// What went wrong and what helps, in the player's language.
    pub fn error(&self, error: &ForbError) -> String {
        match error {
            ForbError::Network(error) => self.network_error(error),
            ForbError::ProviderDown { .. } | ForbError::ProviderUnreachable { .. } => {
                self.error_server_down.into()
            }
            ForbError::AlreadyRunning => self.error_already_running.into(),
            ForbError::InstanceInUse(_) => self.error_in_use.into(),
            ForbError::InvalidName(name) => (self.error_name)(name),
            ForbError::InvalidSettings {
                path,
                line,
                problem,
            } => (self.error_settings)(path, *line, &self.settings_problem(problem)),
            ForbError::UnsupportedVersion(version) => (self.error_unsupported_version)(version),
            ForbError::NoServer(version) => (self.error_no_server)(version),
            ForbError::UnknownVersion(version) => (self.error_unknown_version)(version),
            ForbError::JavaUnavailable { major_version } => (self.error_no_java)(*major_version),
            // The names in Forb's store say nothing to the player.
            ForbError::HashMismatch { path, .. } | ForbError::InvalidContent { path, .. } => {
                match path.split(['/', '\\']).any(|it| it == "store") {
                    true => self.error_damaged_download.into(),
                    false => (self.error_damaged)(path),
                }
            }
            ForbError::Io(error) if error.kind() == ErrorKind::PermissionDenied => {
                self.error_no_permission.into()
            }
            ForbError::Io(error) if error.kind() == ErrorKind::StorageFull => {
                self.error_disk_full.into()
            }
            ForbError::OwnFolder => self.error_own_folder.into(),
            ForbError::Json(_) => self.error_unreadable.into(),
            ForbError::RepeatedInstance(_) => self.error_repeated.into(),
            ForbError::BrokenLoader { loader, reason } => {
                (self.error_loader)(&loader.to_string(), reason)
            }
            ForbError::NoBubblewrap => self.error_no_bubblewrap.into(),
            ForbError::Sandbox(reason) => (self.error_sandbox)(reason),
            ForbError::OffLimits(path) => (self.error_off_limits)(path),
            ForbError::NothingFits(project) => (self.error_nothing_fits)(project),
            ForbError::NoCurseForgeKey => self.error_no_curseforge_key.into(),
            ForbError::WrongCurseForgeKey => self.error_wrong_curseforge_key.into(),
            ForbError::BrokenPack(reason) => (self.error_pack)(reason),
            ForbError::BrokenTheme(reason) => (self.error_theme)(reason),
            ForbError::UnsupportedLoader(loader) => (self.import_no_loader)(loader),
            ForbError::SignIn(error) => self.sign_in_error(error),
            ForbError::NotSignedIn => self.error_not_signed_in.into(),
            ForbError::Keychain(details) => (self.error_keychain)(details),
            ForbError::WrongJava { found, wanted } => (self.error_wrong_java)(*found, *wanted),
            ForbError::LowMemory { free } => (self.error_low_memory)(&self.file_size(*free)),
            ForbError::SomeNotAdded(names) => (self.error_not_added)(&names.join(", ")),
            ForbError::FileFailed {
                name, is_damaged, ..
            } => match is_damaged {
                true => (self.error_file_damaged)(name),
                false => (self.error_file_refused)(name),
            },
            ForbError::RunsAsCopy => self.error_runs_as_copy.into(),
            ForbError::SessionEnded { name, .. } => (self.error_session_ended)(name),
            ForbError::CommandFailed { command, reason } => (self.error_command)(command, reason),
            ForbError::BrokenJava { path, reason } => (self.error_broken_java)(path, reason),
            ForbError::NotAPicture(name) => (self.error_no_picture)(file_name(name)),
            ForbError::NotAProject(link) => (self.error_no_project)(link),
            ForbError::UnknownFile(name) => (self.error_unknown_file)(file_name(name)),
            ForbError::NameTaken(name) => (self.error_name_taken)(name),
            ForbError::UploadRefused(reason) => (self.error_upload)(reason),
            ForbError::NoAnswer { address, .. } => (self.error_no_answer)(address),
            ForbError::NoLoader => self.error_no_loader.into(),
            ForbError::NoWorld => self.error_no_world.into(),
            ForbError::PackDoesntFit { version_id, loader } => {
                let loader = loader.map(|it| format!(" ({it})")).unwrap_or_default();
                (self.error_pack_version)(version_id, &loader)
            }
            ForbError::NoModpack => self.error_no_modpack.into(),
            ForbError::TooManyChanges => self.error_too_many_changes.into(),
            ForbError::MinecraftRefused(message) => (self.error_minecraft_refused)(message),
            ForbError::NoSkin => self.error_no_skin.into(),
            ForbError::StaysInTrash(name) => (self.error_in_trash)(name),
            ForbError::NoSettingsFile => self.error_no_settings_file.into(),
            ForbError::UnknownPreset(name) => (self.error_no_preset)(name),
            ForbError::Busy => self.error_busy.into(),
            ForbError::NoDataFolder(path) => (self.error_no_data)(path),
            ForbError::ServerFailed(log) => (self.error_server_failed)(log),
            ForbError::Malware { file, name, .. } => (self.error_malware)(file, name),
            ForbError::BadSignature(reason) => (self.error_signature)(reason),
            ForbError::NoOptions => self.error_no_options.into(),
            ForbError::SearchRunning => self.error_search_running.into(),
            ForbError::NoModsToSearch => self.error_no_mods_on.into(),
            ForbError::NotACollection(link) => (self.error_no_collection)(link),
            ForbError::EmptyKit => self.error_empty_kit.into(),
            ForbError::SomeDontFit(names) => (self.error_kit_doesnt_fit)(&names.join(", ")),
            ForbError::BrokenUpdate(reason) => (self.error_forb_update)(reason),
            // Rare enough that the details help more than a translation.
            error => (self.error_other)(&error.to_string()),
        }
    }

    /// Says why a game crashed.
    pub fn crash(&self, reason: &CrashReason) -> String {
        match reason {
            CrashReason::OutOfMemory => self.crash_memory.into(),
            CrashReason::Library(name) => (self.crash_library)(name),
            CrashReason::OldJava(by) => (self.crash_old_java)(&by.name),
            CrashReason::Needs {
                by,
                what,
                is_there: false,
            } => (self.crash_missing)(&by.name, what),
            CrashReason::Needs { by, what, .. } => (self.crash_other_version)(&by.name, what),
            CrashReason::Clash(first, second) => (self.crash_clash)(&first.name, &second.name),
            CrashReason::OtherMinecraft(by) => (self.crash_other_minecraft)(&by.name),
            CrashReason::Mod(found) => (self.crash_mod)(&found.name),
            CrashReason::Said(message) => (self.crash_said)(message),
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
            TaskKind::InstallJava { major_version } => format!("{} {major_version}", self.java),
            TaskKind::UpdateMods { count, .. } => (self.updates)(*count),
            TaskKind::Export { name } => format!("{}: {name}", self.export),
        };
        match task.phase {
            TaskPhase::Starting => (self.preparing_version)(&what),
            TaskPhase::Checking => (self.checking_version)(&what),
            TaskPhase::Downloading => (self.downloading_version)(&what),
            TaskPhase::Installing => (self.setting_up)(&what),
        }
    }

    /// What a group of files in a task is called.
    pub fn task_part(&self, part: TaskPartKind) -> &'static str {
        match part {
            TaskPartKind::ClientJar => self.part_client,
            TaskPartKind::Libraries => self.part_libraries,
            TaskPartKind::Assets => self.part_assets,
            TaskPartKind::Java => self.part_java,
            TaskPartKind::Loader => self.part_loader,
            TaskPartKind::Content => self.part_content,
        }
    }

    /// "12.3 MB/s" and "2 min left", once they're known.
    pub fn speed(&self, task: &Task) -> Vec<String> {
        let Some(speed) = task.bytes_per_second else {
            return Vec::new();
        };
        if speed == 0 {
            return vec![self.waiting_for_server.into()];
        }
        let left = task.time_left.map(self.time_left);
        let speed = format!("{}/s", self.megabytes(speed));
        iter::once(speed).chain(left).collect()
    }

    /// "Installing 42%".
    pub fn progress(&self, phase: TaskPhase, fraction: Option<f64>) -> String {
        let percent = fraction.map(|it| (it * 100.) as u32);
        match (phase, percent) {
            (TaskPhase::Downloading | TaskPhase::Installing, Some(percent)) => {
                (self.installing)(percent)
            }
            (TaskPhase::Checking, Some(percent)) => (self.checking)(percent),
            _ => self.starting.into(),
        }
    }

    /// "Played 3 h ago".
    pub fn last_played(&self, instance: &Instance) -> String {
        // The future counts as now.
        match instance.last_played {
            Some(time) => (self.played_ago)(time.elapsed().unwrap_or_default()),
            None => self.not_played.into(),
        }
    }

    /// What goes wrong with other versions in the same preset.
    pub fn preset_conflict(&self, preset: &Preset, instances: &[Instance]) -> Option<String> {
        let conflicts = preset.conflicts(instances);
        let versions = &conflicts.first()?.instances;
        let versions = versions
            .iter()
            .map(|it| format!("{} ({})", it.name, it.version_id));
        let versions: Vec<_> = versions.collect();
        let parts: Vec<_> = conflicts
            .iter()
            .map(|it| self.shared_part(it.part))
            .collect();
        Some((self.share_conflict)(
            &parts.join(", "),
            &versions.join(", "),
        ))
    }

    /// What a preset can share.
    pub fn shared_part(&self, part: SharedPart) -> &'static str {
        match part {
            SharedPart::Options => self.options,
            SharedPart::Servers => self.servers,
            SharedPart::ResourcePacks => self.resource_packs,
            SharedPart::Shaders => self.shaders,
            SharedPart::Worlds => self.worlds,
            SharedPart::ModSettings => self.mod_configs,
        }
    }

    /// The plural of a kind of project.
    pub fn project_kinds(&self, kind: ProjectKind) -> &'static str {
        match kind {
            ProjectKind::Mod => self.mods,
            ProjectKind::Modpack => self.modpacks,
            ProjectKind::ResourcePack => self.resource_packs,
            ProjectKind::Shader => self.shaders,
            ProjectKind::DataPack => self.data_packs,
        }
    }

    /// What a list says about its order.
    pub fn mod_sort(&self, sort: ModSort) -> &'static str {
        match sort {
            ModSort::Updates => self.sort_updates,
            ModSort::Name => self.name,
            ModSort::Changed => self.sort_changed,
            ModSort::Size => self.sort_size,
            ModSort::Problems => self.sort_problems,
        }
    }

    /// The name of a filter for mods.
    pub fn shown_mods(&self, shown: ShownMods) -> &'static str {
        match shown {
            ShownMods::All => self.all_mods,
            ShownMods::Own => self.own_mods,
            ShownMods::Packs => self.pack_mods,
        }
    }

    /// The name of an order of the library.
    pub fn library_sort(&self, sort: LibrarySort) -> &'static str {
        match sort {
            LibrarySort::LastPlayed => self.sort_played,
            LibrarySort::Name => self.sort_name,
            LibrarySort::Playtime => self.playtime,
            LibrarySort::Version => self.version,
        }
    }

    /// The name of an order of screenshots.
    pub fn screenshot_sort(&self, sort: ScreenshotSort) -> &'static str {
        match sort {
            ScreenshotSort::Newest => self.sort_newest,
            ScreenshotSort::Oldest => self.sort_oldest,
            ScreenshotSort::Name => self.sort_name,
        }
    }

    /// The name of a frame's colour.
    pub fn frame_color(&self, frame: Frame) -> &'static str {
        match frame {
            Frame::Pink => self.color_pink,
            Frame::Green => self.color_green,
            Frame::Violet => self.color_violet,
            Frame::Yellow => self.color_yellow,
            Frame::Blue => self.color_blue,
            Frame::Mint => self.color_mint,
            Frame::Lime => self.color_lime,
            Frame::Peach => self.color_peach,
        }
    }

    /// The name of a flower's colour.
    pub fn flower_color(&self, flower: Flower) -> &'static str {
        match flower {
            Flower::Pink => self.color_pink,
            Flower::Yellow => self.color_yellow,
            Flower::Violet => self.color_violet,
            Flower::Orange => self.color_orange,
            Flower::Blue => self.color_blue,
            Flower::Rose => self.color_rose,
            Flower::White => self.color_white,
        }
    }

    /// Why a sign-in failed.
    fn sign_in_error(&self, error: &SignInError) -> String {
        match error {
            SignInError::Declined => self.sign_in_declined.into(),
            SignInError::CodeExpired => self.sign_in_code_expired.into(),
            SignInError::SignInAgain => self.sign_in_again.into(),
            SignInError::AppRefused(details) => (self.sign_in_app_refused)(details),
            SignInError::NoXboxProfile => self.sign_in_no_xbox.into(),
            SignInError::XboxUnavailable => self.sign_in_xbox_unavailable.into(),
            SignInError::AgeCheckNeeded => self.sign_in_age_check.into(),
            SignInError::FamilyNeeded => self.sign_in_family.into(),
            SignInError::XboxBanned => self.sign_in_banned.into(),
            SignInError::XboxTermsNeeded => self.sign_in_terms.into(),
            SignInError::NoMinecraft => self.sign_in_no_minecraft.into(),
            SignInError::NoPlayerName => self.sign_in_no_name.into(),
            SignInError::UnexpectedAnswer { status, .. } if *status >= 500 => {
                self.error_server_down.into()
            }
            error => (self.error_other)(&error.to_string()),
        }
    }

    /// What's wrong with the connection.
    fn network_error(&self, error: &NetworkError) -> String {
        match error {
            NetworkError::HostNotFound { .. }
            | NetworkError::ConnectionFailed { .. }
            | NetworkError::ConnectionReset { .. }
            | NetworkError::Timeout { .. } => self.error_offline.into(),
            NetworkError::RateLimited { .. } => self.error_server_down.into(),
            NetworkError::BadStatus { status, .. } if *status >= 500 => {
                self.error_server_down.into()
            }
            NetworkError::BadStatus { origin, status } => {
                (self.error_refused)(&crate::host_of(origin), *status)
            }
            error => (self.error_other)(&error.to_string()),
        }
    }

    /// What's wrong in a file with settings.
    fn settings_problem(&self, problem: &SettingsProblem) -> String {
        match problem {
            SettingsProblem::TooNew(_) => self.settings_too_new.into(),
            SettingsProblem::Missing(name) => (self.settings_missing)(name),
            SettingsProblem::Unknown(name) => (self.settings_unknown)(name),
            SettingsProblem::Repeated(name) => (self.settings_repeated)(name),
            SettingsProblem::NeedsQuotes(name) => (self.settings_quotes)(name),
            SettingsProblem::WrongValue(name) => (self.settings_wrong)(name),
            SettingsProblem::SecondLoader(_) => self.settings_second_loader.into(),
            SettingsProblem::Syntax(details) => details.clone(),
        }
    }
}
