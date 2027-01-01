//! The texts by the part of the window that shows them, or in `CommonTexts` if several do.

use std::time::Duration;

use forb_core::{Day, SpikeCause};

/// Texts that several parts of the window show.
#[derive(Debug)]
pub struct CommonTexts {
    pub home: &'static str,
    pub settings: &'static str,
    pub java: &'static str,
    pub new_instance: &'static str,
    pub quit: &'static str,
    pub close: &'static str,
    pub cancel: &'static str,
    pub create: &'static str,
    pub search: &'static str,
    pub loading: &'static str,
    /// With the size.
    pub free_space: fn(&str) -> String,
    /// With the time since then.
    pub played_ago: fn(Duration) -> String,
    /// With the time since then.
    pub ago: fn(Duration) -> String,
    pub not_played: &'static str,
    /// With the time in all.
    pub time_played: fn(Duration) -> String,
    /// A length of time, e.g., "2 h 5 min".
    pub duration: fn(Duration) -> String,
    pub name: &'static str,
    pub version: &'static str,
    pub mod_loader: &'static str,
    /// With the loader and the version of Minecraft.
    pub loader_unavailable: fn(&str, &str) -> String,
    pub import: &'static str,
    pub nothing_to_import: &'static str,
    /// With the loader.
    pub import_no_loader: fn(&str) -> String,
    pub try_again: &'static str,
    pub open: &'static str,
    pub play: &'static str,
    pub stop: &'static str,
    pub starting: &'static str,
    pub stopping: &'static str,
    /// With the progress in percent.
    pub installing: fn(u32) -> String,
    pub open_folder: &'static str,
    pub no_matches: &'static str,
    pub mods: &'static str,
    pub mods_next_start: &'static str,
    pub update: &'static str,
    /// What's being installed, with the number of mods.
    pub updates: fn(usize) -> String,
    pub undo: &'static str,
    pub worlds: &'static str,
    pub no_worlds: &'static str,
    pub screenshots: &'static str,
    pub switch_off: &'static str,
    pub remove: &'static str,
    pub modpacks: &'static str,
    pub resource_packs: &'static str,
    pub shaders: &'static str,
    pub install: &'static str,
    pub installed: &'static str,
    /// With the version.
    pub beta: fn(&str) -> String,
    pub website: &'static str,
    pub nothing_found: &'static str,
    pub rename: &'static str,
    pub duplicate: &'static str,
    /// With the name.
    pub copy_of: fn(&str) -> String,
    pub move_to_trash: &'static str,
    /// With the name.
    pub delete_question: fn(&str) -> String,
    pub progress: &'static str,
    pub memory: &'static str,
    pub memory_automatic: &'static str,
    /// With what every instance uses.
    pub as_everywhere: fn(&str) -> String,
    pub accounts: &'static str,
    pub sign_in: &'static str,
    pub add_account: &'static str,
    pub more: &'static str,
    pub data_packs: &'static str,
    pub sort_newest: &'static str,
    pub sort_oldest: &'static str,
    pub whats_new: &'static str,
    pub sort_by: &'static str,
    pub get_missing: &'static str,
    pub other_version: &'static str,
    pub add: &'static str,
    pub next: &'static str,
    pub edit: &'static str,
    pub add_server: &'static str,
    pub save: &'static str,
    pub servers: &'static str,
    pub change_version: &'static str,
    pub export: &'static str,
    pub exported: &'static str,
    pub options: &'static str,
    pub playtime: &'static str,
    pub automatic: &'static str,
    pub own_java: &'static str,
    pub one_world: &'static str,
    /// With what they share, and the instances with their versions.
    pub share_conflict: fn(&str, &str) -> String,
    pub mod_configs: &'static str,
    pub offline_name: &'static str,
    pub skins: &'static str,
    /// With the instance.
    pub server_of: fn(&str) -> String,
    pub upload: &'static str,
    pub show_file: &'static str,
    pub news: &'static str,
    pub searching: &'static str,
    pub all_updates: &'static str,
    pub sort_played: &'static str,
    pub restart: &'static str,
    pub sort_name: &'static str,
    pub session_ended: &'static str,
    pub support_creators: &'static str,
    pub from_website: &'static str,
    pub blocked_downloads: &'static str,
    pub find_bad_mod: &'static str,
    pub done: &'static str,
    pub add_collection: &'static str,
    pub make_small: &'static str,
    pub browse_online: &'static str,
    pub window: &'static str,
    pub frame: &'static str,
    pub flower: &'static str,
    pub color_pink: &'static str,
    pub color_green: &'static str,
    pub color_violet: &'static str,
    pub color_yellow: &'static str,
    pub color_blue: &'static str,
    pub color_mint: &'static str,
    pub color_lime: &'static str,
    pub color_peach: &'static str,
    pub color_orange: &'static str,
    pub color_rose: &'static str,
    pub color_white: &'static str,
    pub newest_screenshot: &'static str,
    pub own_picture: &'static str,
    /// When something was, e.g., "Yesterday".
    pub day: fn(Day) -> String,
    /// With the day.
    pub played_on: fn(Day) -> String,
    /// For a world or a picture that Forb can't read.
    pub world_broken: &'static str,
    /// The frame, flower and picture of an instance.
    pub window_look: &'static str,
    /// With the number.
    pub percent: fn(u32) -> String,
    /// What comes before the part of a number that's less than 1.
    pub decimal: char,
    pub about_forb: &'static str,
}

/// The window around the pages, and dialogs that belong to no page.
#[derive(Debug)]
pub struct WindowTexts {
    pub close_tab: &'static str,
    pub quit_server: &'static str,
    pub quit_server_details: &'static str,
    pub stop_and_quit: &'static str,
    pub restart_server: &'static str,
    pub stop_and_restart: &'static str,
    pub try_again_now: &'static str,
    pub choose_other_folder: &'static str,
    pub start_fresh: &'static str,
    pub start_fresh_hint: &'static str,
    pub cannot_start: &'static str,
    pub no_loader: &'static str,
    pub which_world: &'static str,
    /// With how many.
    pub delete_files_question: fn(usize) -> String,
    pub delete_file_details: &'static str,
    /// With the name.
    pub remove_one_question: fn(&str) -> String,
    pub remove_one_details: &'static str,
    /// With the version.
    pub new_forb: fn(&str) -> String,
    pub forb_updated: &'static str,
    /// With the name.
    pub replace_kit: fn(&str) -> String,
    pub replace_kit_details: &'static str,
    pub replace: &'static str,
    pub kit_saved: &'static str,
    pub blocked_downloads_hint: &'static str,
    pub playing_now: &'static str,
    /// With how much is used and how much there is, in GB.
    pub memory_of: fn(&str, &str) -> String,
    /// With the processor's part in percent, and `memory_of`.
    pub computer_load: fn(&str, &str) -> String,
    pub include: &'static str,
    pub snapshots: &'static str,
    pub betas: &'static str,
    pub alphas: &'static str,
    pub copied: &'static str,
    /// With the name.
    pub more_for: fn(&str) -> String,
    pub cut: &'static str,
    pub copy: &'static str,
    pub paste: &'static str,
    pub select_all: &'static str,
    pub redo: &'static str,
    pub minimize: &'static str,
    /// What macOS calls making a window as big as it needs.
    pub zoom: &'static str,
    pub next_tab: &'static str,
    pub previous_tab: &'static str,
    pub help: &'static str,
    pub free_software: &'static str,
    pub copy_about: &'static str,
    pub forbs_logs: &'static str,
    pub look_for_update: &'static str,
    pub license: &'static str,
    pub hide_forb: &'static str,
    pub hide_others: &'static str,
    pub show_others: &'static str,
}

/// Home, with every instance.
#[derive(Debug)]
pub struct HomeTexts {
    pub library_empty: &'static str,
    pub library_empty_hint: &'static str,
    pub own_instance: &'static str,
    pub running: &'static str,
    pub show_as_list: &'static str,
    pub show_as_cards: &'static str,
    pub open_file: &'static str,
    /// With the instance.
    pub was_deleted: fn(&str) -> String,
    pub show_all: &'static str,
    /// With the folder, and how many instances it has.
    pub folder_count: fn(&str, usize) -> String,
    pub jump_back_in: &'static str,
    /// With the instance.
    pub world_in: fn(&str) -> String,
    /// With the instance.
    pub server_in: fn(&str) -> String,
    pub nothing_played: &'static str,
    pub show_updates: &'static str,
    /// With the time.
    pub running_for: fn(&str) -> String,
    /// With the number of updates, and of the instances that have some.
    pub updates_in: fn(usize, usize) -> String,
    /// With a whole date.
    pub last_played: fn(Day) -> String,
}

/// The page of an instance, with its menus and dialogs.
#[derive(Debug)]
pub struct InstanceTexts {
    pub instance_options: &'static str,
    pub show_log: &'static str,
    pub log: &'static str,
    /// With the player's name.
    pub plays_as: fn(&str) -> String,
    /// Shown below a path, with the mod's name if it's known, and whether it wanted to
    /// change something there.
    pub blocked: fn(Option<&str>, bool) -> String,
    pub blocked_forever: &'static str,
    pub blocked_before: &'static str,
    pub allow: &'static str,
    pub allow_hint: &'static str,
    pub dismiss: &'static str,
    pub restart_question: &'static str,
    pub restart_details: &'static str,
    pub delete_details: &'static str,
    pub add_files: &'static str,
    pub add_world: &'static str,
    pub export_whole: &'static str,
    pub export_notes: &'static str,
    pub export_whole_hint: &'static str,
    pub export_modrinth_hint: &'static str,
    pub export_curseforge_hint: &'static str,
    pub summary: &'static str,
    pub notes: &'static str,
    pub notes_hint: &'static str,
    pub choose_icon: &'static str,
    pub pack_version: &'static str,
    pub folder: &'static str,
    pub no_folder: &'static str,
    pub new_folder: &'static str,
    pub make_shortcut: &'static str,
    pub open_server: &'static str,
    pub start_anyway: &'static str,
    pub default_account: &'static str,
    pub plays_with: &'static str,
    pub counts_playtime: &'static str,
    pub channel: &'static str,
    pub channel_hint: &'static str,
    pub channel_same: &'static str,
    pub channel_release: &'static str,
    pub channel_beta: &'static str,
    pub channel_alpha: &'static str,
    pub no_preset: &'static str,
    pub preset: &'static str,
    pub preset_hint: &'static str,
    /// With the name.
    pub play_offline: fn(&str) -> String,
    pub offline_hint: &'static str,
    pub play_demo: &'static str,
    /// With the port.
    pub play_debugger: fn(u16) -> String,
    pub copied_along: &'static str,
    pub use_options: &'static str,
    pub save_kit: &'static str,
    pub save_kit_hint: &'static str,
    pub undo_pack: &'static str,
    pub redo_pack: &'static str,
    pub undo_pack_question: &'static str,
    pub undo_pack_details: &'static str,
    pub go_back: &'static str,
    pub read_report: &'static str,
    pub options_saved: &'static str,
    /// With the time.
    pub playing_for: fn(&str) -> String,
    pub last_session: &'static str,
    pub while_you_play: &'static str,
    pub live: &'static str,
    pub swaps: &'static str,
    /// With what it shows now.
    pub show_something_else: fn(&str) -> String,
    pub move_panel: &'static str,
    pub open_large: &'static str,
    pub play_beside: &'static str,
    pub beside_hint: &'static str,
    pub more_ways_to_play: &'static str,
    pub cpu: &'static str,
    pub session_empty: &'static str,
    pub no_spikes: &'static str,
    /// With how many there were, the seconds of the longest one, and its reason.
    pub spikes: fn(usize, &str, SpikeCause) -> String,
    pub remove_icon: &'static str,
    pub choose_screenshot: &'static str,
    pub general: &'static str,
    pub reimport: &'static str,
    pub reimport_hint: &'static str,
    /// With the instance.
    pub reimport_question: fn(&str) -> String,
    pub reimport_details: &'static str,
    pub reimported: &'static str,
    pub cpu_over_time: &'static str,
}

/// Mods, packs and their updates.
#[derive(Debug)]
pub struct FilesTexts {
    pub no_mods: &'static str,
    pub search_updates: &'static str,
    pub searching_updates: &'static str,
    pub up_to_date: &'static str,
    /// With the number of files that can't be checked.
    pub unknown_files: fn(usize) -> String,
    /// Why a file can't be checked, with the name of its platform.
    pub no_answer_from: fn(&str) -> String,
    /// Short, with the number of mods.
    pub update_mods: fn(usize) -> String,
    /// With the new version, and how many mods it needs that are updated too.
    pub update_to: fn(&str, usize) -> String,
    /// With the progress in percent.
    pub updating: fn(u32) -> String,
    /// Short, for mods that have one.
    pub beta_label: &'static str,
    /// With the mod and the beta's version.
    pub beta_there: fn(&str, &str) -> String,
    pub beta_hint: &'static str,
    pub use_beta: &'static str,
    /// What that does, with the number of files.
    pub undo_update: fn(usize) -> String,
    pub sort_updates: &'static str,
    pub sort_changed: &'static str,
    pub sort_size: &'static str,
    pub sort_problems: &'static str,
    /// With how many.
    pub selected: fn(usize) -> String,
    pub switch_on: &'static str,
    pub copy_mod_list: &'static str,
    pub add_pack: &'static str,
    pub pack_on: &'static str,
    pub no_shaders: &'static str,
    pub no_resource_packs: &'static str,
    pub mod_unreadable: &'static str,
    /// With the loaders that the mod is for.
    pub mod_wrong_loader: fn(&str) -> String,
    pub mod_wrong_minecraft: &'static str,
    /// With the ID of the mod.
    pub mod_missing: fn(&str) -> String,
    pub mod_needs_loader: &'static str,
    /// With the mod that it needs.
    pub mod_off: fn(&str) -> String,
    /// With the mod that it needs.
    pub mod_other_version: fn(&str) -> String,
    /// With the other mod.
    pub mod_breaks: fn(&str) -> String,
    pub add_loader: &'static str,
    pub mod_twice: &'static str,
    pub lock_mod: &'static str,
    pub mod_settings: &'static str,
    pub pack_link_hint: &'static str,
    pub worlds_backed_up: &'static str,
    pub nothing_missing: &'static str,
    pub give_packs: &'static str,
    pub gave_packs: &'static str,
    pub has_packs: &'static str,
    pub no_other_instances: &'static str,
    pub no_modded: &'static str,
    pub update_everywhere: &'static str,
    pub not_searched: &'static str,
    pub look_at: &'static str,
    pub why_here: &'static str,
    pub needed_by: &'static str,
    pub needs_these: &'static str,
    pub needed_by_none: &'static str,
    /// With the modpack.
    pub came_with: fn(&str) -> String,
    /// With the platform.
    pub came_from: fn(&str) -> String,
    pub came_from_nowhere: &'static str,
    /// With the mods that need it.
    pub remove_needed: fn(&str) -> String,
    pub remove_question: &'static str,
    pub suggestions: &'static str,
    pub suggestions_hint: &'static str,
    pub no_suggestions: &'static str,
    /// With the mods.
    pub suggested_by: fn(&str) -> String,
    pub group: &'static str,
    pub new_group: &'static str,
    pub new_group_hint: &'static str,
    pub no_group: &'static str,
    pub other_mods: &'static str,
    pub rename_group: &'static str,
    pub remove_group: &'static str,
    pub switch_all_on: &'static str,
    pub switch_all_off: &'static str,
    pub all_mods: &'static str,
    pub own_mods: &'static str,
    pub pack_mods: &'static str,
    pub no_mods_like_this: &'static str,
    /// With the version.
    pub is_out: fn(&str) -> String,
    /// With how many.
    pub cannot_check: fn(usize) -> String,
}

/// Worlds and servers of an instance.
#[derive(Debug)]
pub struct PlacesTexts {
    pub play_world: &'static str,
    pub hardcore: &'static str,
    pub survival: &'static str,
    pub creative: &'static str,
    pub adventure: &'static str,
    pub spectator: &'static str,
    pub show_folder: &'static str,
    pub copy_seed: &'static str,
    pub back_up: &'static str,
    pub restore: &'static str,
    pub restore_question: &'static str,
    pub restore_details: &'static str,
    pub add_data_pack: &'static str,
    pub reset_icon: &'static str,
    pub delete_world_details: &'static str,
    pub server_offline: &'static str,
    pub join: &'static str,
    pub ask_again: &'static str,
    pub copy_address: &'static str,
    pub move_up: &'static str,
    pub address: &'static str,
    pub takes_packs: &'static str,
    pub no_servers: &'static str,
    /// With the way to play a world, and when that was.
    pub world_facts: fn(&str, Day) -> String,
    pub newer_world: &'static str,
    pub no_old_worlds: &'static str,
    /// With how many play, how many can, and how long the answer took, in milliseconds.
    pub players_on: fn(u32, u32, u128) -> String,
    pub world_backed_up: &'static str,
    pub world_restored: &'static str,
    pub data_pack_added: &'static str,
}

/// Running games, their logs and crashes.
#[derive(Debug)]
pub struct GamesTexts {
    pub crashed_last_time: &'static str,
    pub did_not_start: &'static str,
    pub log_empty: &'static str,
    pub copy_log: &'static str,
    pub filter: &'static str,
    pub only_problems: &'static str,
    pub wrap_lines: &'static str,
    pub last_game: &'static str,
    pub crash_report: &'static str,
    pub upload_log: &'static str,
    pub upload_log_details: &'static str,
    pub game_ready: &'static str,
    /// With the time played today.
    pub break_title: fn(&str) -> String,
    pub break_text: &'static str,
    /// With the mod.
    pub switch_off_one: fn(&str) -> String,
    /// With the mod.
    pub switch_off_question: fn(&str) -> String,
    /// With the mods that need it.
    pub switch_off_needing: fn(&str) -> String,
    /// With how many mods there are, and about how many starts it takes.
    pub find_bad_mod_details: fn(usize, usize) -> String,
    pub start_search: &'static str,
    pub search_started: &'static str,
    /// With how many mods are on, and how many there are.
    pub search_on: fn(usize, usize) -> String,
    /// With about how many starts are left.
    pub search_next: fn(usize) -> String,
    pub problem_gone: &'static str,
    pub problem_there: &'static str,
    pub stop_search: &'static str,
    /// With the mod.
    pub search_found: fn(&str) -> String,
    /// With the mods.
    pub search_found_together: fn(&str) -> String,
    pub search_no_mod: &'static str,
    pub leave_on: &'static str,
    pub search_answer: &'static str,
}

/// The server of an instance.
#[derive(Debug)]
pub struct ServerTexts {
    pub start_server: &'static str,
    pub end_server: &'static str,
    pub end_server_hint: &'static str,
    pub no_quilt_servers: &'static str,
    pub server_hint: &'static str,
    pub server_port: &'static str,
    pub server_port_hint: &'static str,
    pub server_port_wrong: &'static str,
    pub new_world: &'static str,
    pub server_world_hint: &'static str,
    /// With the address for this computer, and the one for others in the network.
    pub server_where: fn(&str, &str) -> String,
    /// With the address in the network, and the port.
    pub server_friends: fn(&str, u16) -> String,
    pub eula_agree: &'static str,
    pub eula_read: &'static str,
}

/// Making and importing instances.
#[derive(Debug)]
pub struct NewInstanceTexts {
    /// The name of the game in the language's letters.
    pub minecraft: &'static str,
    pub loader_versions_missing: &'static str,
    pub new_instance_hint: &'static str,
    pub creating_hint: &'static str,
    pub import_all: &'static str,
    /// With how many.
    pub import_some: fn(usize) -> String,
    pub import_hint: &'static str,
    pub import_waiting: &'static str,
    pub import_copying: &'static str,
    /// With the part.
    pub import_own_part: fn(&str) -> String,
    pub import_unreadable: &'static str,
    pub starter_kit: &'static str,
    pub no_kits: &'static str,
    pub no_kit: &'static str,
    pub start_from: &'static str,
    pub blank: &'static str,
    pub modpack_file: &'static str,
    pub choose_file: &'static str,
    pub modpack_file_hint: &'static str,
    pub or_a_link: &'static str,
}

/// The browser for Modrinth and CurseForge.
#[derive(Debug)]
pub struct BrowserTexts {
    /// With the number of downloads, e.g., "1.2M".
    pub downloads: fn(&str) -> String,
    pub install_version: &'static str,
    pub show_more: &'static str,
    pub categories: &'static str,
    pub sort_best: &'static str,
    pub sort_downloads: &'static str,
    pub sort_updated: &'static str,
    pub link_issues: &'static str,
    pub link_source: &'static str,
    pub link_wiki: &'static str,
    pub link_discord: &'static str,
    pub about: &'static str,
    /// With the time since then.
    pub updated_ago: fn(Duration) -> String,
    pub open_website: &'static str,
    pub from_website_hint: &'static str,
    pub from_website_trust: &'static str,
    pub from_website_waiting: &'static str,
    pub no_downloads_folder: &'static str,
    pub added: &'static str,
    pub collection_hint: &'static str,
    pub collection_details: &'static str,
    pub add_everything: &'static str,
    pub save_as_kit: &'static str,
    pub empty_collection: &'static str,
    pub any_loader: &'static str,
    pub any_version: &'static str,
}

/// Choosing another version of something.
#[derive(Debug)]
pub struct VersionsTexts {
    pub no_changelog: &'static str,
    pub use_version: &'static str,
    pub pack_version_hint: &'static str,
    pub add_pack_hint: &'static str,
    pub change_version_hint: &'static str,
    pub back_up_first: &'static str,
    pub follows: &'static str,
    pub follows_nothing: &'static str,
    pub follows_releases: &'static str,
    pub follows_snapshots: &'static str,
    pub looking_at_mods: &'static str,
    /// With how many are ready, how many there are, and the version of Minecraft.
    pub mods_ready: fn(usize, usize, &str) -> String,
    /// With the mods.
    pub mods_only_test: fn(&str) -> String,
    /// With the mods.
    pub mods_waiting: fn(&str) -> String,
    /// With how many.
    pub mods_unknown: fn(usize) -> String,
}

/// Screenshots, small and big.
#[derive(Debug)]
pub struct ScreenshotsTexts {
    pub no_screenshots: &'static str,
    pub group_by_instance: &'static str,
    pub picture: &'static str,
    pub previous_picture: &'static str,
    pub next_picture: &'static str,
    pub picture_failed: &'static str,
    pub open_outside: &'static str,
    pub picture_size: &'static str,
    /// With how many.
    pub chosen: fn(usize) -> String,
    pub copy_picture: &'static str,
    pub upload_picture: &'static str,
    pub upload_picture_details: &'static str,
    pub show_in_window: &'static str,
    /// With the screenshot.
    pub choose_this: fn(&str) -> String,
}

/// Skins and capes.
#[derive(Debug)]
pub struct SkinsTexts {
    pub my_skins: &'static str,
    pub no_skins: &'static str,
    pub skins_sign_in: &'static str,
    pub wide_arms: &'static str,
    pub slim_arms: &'static str,
    pub wear_skin: &'static str,
    pub skin_worn: &'static str,
    pub keep_skin: &'static str,
    pub no_cape: &'static str,
    pub capes: &'static str,
    pub elytra: &'static str,
    pub copy_skin: &'static str,
    pub player_name_hint: &'static str,
    pub show: &'static str,
    pub skin_changed: &'static str,
    pub cape_changed: &'static str,
    pub no_capes: &'static str,
    pub looks_changed: &'static str,
    pub undo_looks: &'static str,
    pub spin: &'static str,
    pub stop_spinning: &'static str,
    pub spin_speed: &'static str,
    /// How big the figure of the player is.
    pub skin_zoom: &'static str,
    pub for_player: &'static str,
    pub add_file: &'static str,
}

/// Accounts and signing in.
#[derive(Debug)]
pub struct AccountsTexts {
    pub is_default: &'static str,
    pub make_default: &'static str,
    pub sign_out: &'static str,
    /// With the website.
    pub sign_in_steps: fn(&str) -> String,
    pub copy_and_open: &'static str,
    pub sign_in_waiting: &'static str,
    pub sign_in_finishing: &'static str,
    pub offline_name_hint: &'static str,
    pub sign_in_about: &'static str,
}

/// News, playtime and supporting creators.
#[derive(Debug)]
pub struct NewsTexts {
    pub release_notes: &'static str,
    pub only_releases: &'static str,
    pub choose_version: &'static str,
    pub playtime_empty: &'static str,
    /// With how many.
    pub last_days: fn(usize) -> String,
    pub support_hint: &'static str,
    pub support_none: &'static str,
}

/// The settings of Forb and of games.
#[derive(Debug)]
pub struct SettingsTexts {
    /// With the example.
    pub example: fn(&str) -> String,
    pub sandbox: &'static str,
    pub sandbox_on: &'static str,
    pub sandbox_off: &'static str,
    pub sandbox_limits: &'static str,
    pub sandbox_question: &'static str,
    pub sandbox_risks: &'static str,
    pub add_folder: &'static str,
    /// With the folders.
    pub private_folder_question: fn(&str) -> String,
    pub private_folder_risks: &'static str,
    pub allow_anyway: &'static str,
    pub folder_write: &'static str,
    pub theme: &'static str,
    pub theme_light: &'static str,
    pub theme_dark: &'static str,
    pub theme_ocean: &'static str,
    pub theme_lavender: &'static str,
    pub theme_cherry: &'static str,
    pub theme_honey: &'static str,
    pub theme_alucard: &'static str,
    pub theme_catppuccin_latte: &'static str,
    pub theme_catppuccin_frappe: &'static str,
    pub theme_catppuccin_macchiato: &'static str,
    pub theme_catppuccin_mocha: &'static str,
    pub theme_dracula: &'static str,
    pub theme_everforest_dark: &'static str,
    pub theme_everforest_light: &'static str,
    pub theme_gruvbox_dark: &'static str,
    pub theme_gruvbox_light: &'static str,
    pub theme_nord: &'static str,
    pub theme_rose_pine: &'static str,
    pub theme_rose_pine_dawn: &'static str,
    pub theme_tokyo_night: &'static str,
    pub light_theme: &'static str,
    pub dark_theme: &'static str,
    pub as_the_system: &'static str,
    pub language: &'static str,
    pub every_instance: &'static str,
    pub every_instance_hint: &'static str,
    pub java_arguments: &'static str,
    pub arguments_automatic: &'static str,
    pub arguments_own: &'static str,
    pub variables: &'static str,
    pub variables_hint: &'static str,
    pub variables_of_instance: &'static str,
    /// With the line.
    pub bad_variable: fn(&str) -> String,
    pub set_myself: &'static str,
    pub only_this_instance: &'static str,
    /// With the size, and the number of mods.
    pub memory_for_mods: fn(&str, usize) -> String,
    /// With the arguments.
    pub arguments_chosen: fn(&str) -> String,
    /// With the version.
    pub java_mojang: fn(u32) -> String,
    /// With the version.
    pub java_newer: fn(u32) -> String,
    pub java_downloaded: &'static str,
    pub choose_java: &'static str,
    pub choose: &'static str,
    pub other_file: &'static str,
    pub window_size: &'static str,
    pub window_hint: &'static str,
    pub fullscreen: &'static str,
    pub starts_in: &'static str,
    pub main_menu: &'static str,
    pub one_server: &'static str,
    pub world_folder_hint: &'static str,
    pub server_address_hint: &'static str,
    pub commands: &'static str,
    pub commands_hint: &'static str,
    pub command_before: &'static str,
    pub command_wrapper: &'static str,
    pub command_after: &'static str,
    pub library_from_game: &'static str,
    pub warnings: &'static str,
    pub warnings_hint: &'static str,
    pub memory_warning: &'static str,
    pub memory_warning_hint: &'static str,
    pub kosmickrisp_hint: &'static str,
    pub more_settings: &'static str,
    pub font: &'static str,
    pub text_size: &'static str,
    pub show_playtime: &'static str,
    pub show_load: &'static str,
    pub new_theme: &'static str,
    pub new_theme_hint: &'static str,
    pub while_playing: &'static str,
    pub forb_stays: &'static str,
    pub forb_hides: &'static str,
    pub forb_quits: &'static str,
    pub forb_quits_hint: &'static str,
    pub menu_bar: &'static str,
    pub menu_bar_hint: &'static str,
    pub notifications: &'static str,
    pub notifications_hint: &'static str,
    pub back_up_worlds: &'static str,
    pub back_up_worlds_hint: &'static str,
    pub look_for_forb: &'static str,
    pub folders: &'static str,
    pub folders_hint: &'static str,
    pub internet: &'static str,
    pub proxy: &'static str,
    pub downloads_at_once: &'static str,
    pub downloads_hint: &'static str,
    pub after_restart: &'static str,
    pub presets: &'static str,
    pub from_instance: &'static str,
    pub new_preset: &'static str,
    pub presets_hint: &'static str,
    pub preset_unused: &'static str,
    pub storage: &'static str,
    pub data_folder: &'static str,
    pub move_data: &'static str,
    pub storage_minecraft: &'static str,
    pub storage_downloads: &'static str,
    pub storage_downloads_hint: &'static str,
    pub storage_lists: &'static str,
    pub storage_again: &'static str,
    pub free_storage: &'static str,
    /// With what it is, and its size.
    pub free_storage_question: fn(&str, &str) -> String,
    pub instances: &'static str,
    pub open_settings_file: &'static str,
    pub kits_hint: &'static str,
    pub own_defaults: &'static str,
    pub own_defaults_on: &'static str,
    pub defaults_hint: &'static str,
    pub starter_kits: &'static str,
    pub less_motion: &'static str,
    pub ready_notification: &'static str,
    pub ready_notification_hint: &'static str,
    pub play_reminder: &'static str,
    pub play_reminder_hint: &'static str,
    pub never: &'static str,
    /// With how many.
    pub hours_short: fn(u32) -> String,
    pub malware_check: &'static str,
    pub malware_check_hint: &'static str,
    pub save_battery: &'static str,
    pub discord: &'static str,
    pub discord_hint: &'static str,
    pub save_battery_hint: &'static str,
    /// With the argument.
    pub argument_no_dash: fn(&str) -> String,
    /// With how much it wants, and how much there is.
    pub argument_memory: fn(&str, &str) -> String,
    /// With the version of Java, and what it says.
    pub argument_refused: fn(u32, &str) -> String,
    /// With the version of Java, and what it says.
    pub argument_ignored: fn(u32, &str) -> String,
    pub curseforge_key: &'static str,
    pub curseforge_key_hint: &'static str,
    pub curseforge_key_wrong: &'static str,
    pub advanced: &'static str,
    pub user_agent: &'static str,
    pub user_agent_hint: &'static str,
    pub user_agent_wrong: &'static str,
    pub microsoft_app: &'static str,
    pub microsoft_app_hint: &'static str,
    pub discord_app: &'static str,
    pub discord_app_hint: &'static str,
    pub app_wrong: &'static str,
    pub text_part: &'static str,
    pub safety: &'static str,
    pub forbs_window: &'static str,
    pub background: &'static str,
    pub gradient: &'static str,
    pub flowers: &'static str,
    pub flowers_hint: &'static str,
    pub crash_notifications: &'static str,
    pub proxy_hint: &'static str,
    pub proxy_none: &'static str,
    pub downloads_automatic: &'static str,
    pub graphics: &'static str,
    pub start_part: &'static str,
    pub downloaded_files: &'static str,
    pub folders_part: &'static str,
    pub forb_in_menu_bar: &'static str,
    pub forb_in_menu_bar_hint: &'static str,
    pub tray_icon: &'static str,
    pub forb_in_tray: &'static str,
    pub proxy_wrong: &'static str,
    /// With the most that are possible.
    pub downloads_wrong: fn(u32) -> String,
}

/// What Forb is working on, in the progress bar.
#[derive(Debug)]
pub struct TasksTexts {
    /// With the progress in percent.
    pub checking: fn(u32) -> String,
    pub part_content: &'static str,
    /// With the version.
    pub preparing_version: fn(&str) -> String,
    /// With the version.
    pub checking_version: fn(&str) -> String,
    /// With the version.
    pub downloading_version: fn(&str) -> String,
    /// With how much longer it takes.
    pub time_left: fn(Duration) -> String,
    /// With the version.
    pub setting_up: fn(&str) -> String,
    pub part_client: &'static str,
    pub part_libraries: &'static str,
    pub part_assets: &'static str,
    pub part_java: &'static str,
    pub part_loader: &'static str,
    /// With how many files.
    pub retrying: fn(usize) -> String,
    pub details: &'static str,
    pub waiting_for_server: &'static str,
    /// With how many.
    pub task_count: fn(usize) -> String,
}

/// Short messages and notifications.
#[derive(Debug)]
pub struct MessagesTexts {
    pub show_forb: &'static str,
    /// With the instance.
    pub play_this: fn(&str) -> String,
    /// With the instance.
    pub stop_this: fn(&str) -> String,
    /// With the places.
    pub added_to: fn(&str) -> String,
    pub now_installed: &'static str,
    pub now_updated: &'static str,
    pub import_done: &'static str,
    /// With the name.
    pub pack_question: fn(&str) -> String,
    /// With how many files it downloads, and their size.
    pub pack_files: fn(usize, &str) -> String,
    /// With the size.
    pub pack_unpacked: fn(&str) -> String,
    /// With how many.
    pub mods_are_off: fn(usize) -> String,
    pub link_copied: &'static str,
    pub is_newest: &'static str,
}

/// What went wrong.
#[derive(Debug)]
pub struct ErrorsTexts {
    /// With the exit code.
    pub crashed: fn(i32) -> String,
    pub killed: &'static str,
    /// With the project.
    pub error_nothing_fits: fn(&str) -> String,
    /// With the reason.
    pub error_pack: fn(&str) -> String,
    /// With the reason.
    pub error_theme: fn(&str) -> String,
    pub sign_in_declined: &'static str,
    pub sign_in_code_expired: &'static str,
    pub sign_in_again: &'static str,
    /// With the details.
    pub sign_in_app_refused: fn(&str) -> String,
    pub sign_in_no_xbox: &'static str,
    pub sign_in_xbox_unavailable: &'static str,
    pub sign_in_age_check: &'static str,
    pub sign_in_family: &'static str,
    pub sign_in_banned: &'static str,
    pub sign_in_terms: &'static str,
    pub sign_in_no_minecraft: &'static str,
    pub sign_in_no_name: &'static str,
    pub error_offline: &'static str,
    pub error_not_signed_in: &'static str,
    /// With the details.
    pub error_keychain: fn(&str) -> String,
    pub error_server_down: &'static str,
    pub error_already_running: &'static str,
    pub error_in_use: &'static str,
    /// With the name.
    pub error_name: fn(&str) -> String,
    /// With the file, the line and the problem.
    pub error_settings: fn(&str, usize, &str) -> String,
    /// With the version.
    pub error_unsupported_version: fn(&str) -> String,
    /// With the version.
    pub error_no_server: fn(&str) -> String,
    /// With the version.
    pub error_unknown_version: fn(&str) -> String,
    /// With the version of Java.
    pub error_no_java: fn(u32) -> String,
    /// With the file.
    pub error_damaged: fn(&str) -> String,
    /// With the loader and the reason.
    pub error_loader: fn(&str, &str) -> String,
    pub error_no_bubblewrap: &'static str,
    /// With the reason.
    pub error_sandbox: fn(&str) -> String,
    /// With the path.
    pub error_off_limits: fn(&str) -> String,
    pub error_no_permission: &'static str,
    pub error_disk_full: &'static str,
    pub error_own_folder: &'static str,
    pub error_unreadable: &'static str,
    pub error_damaged_download: &'static str,
    /// With the website, and the status of its answer.
    pub error_refused: fn(&str, u16) -> String,
    pub error_repeated: &'static str,
    /// With the details in English.
    pub error_other: fn(&str) -> String,
    pub settings_too_new: &'static str,
    /// With the setting.
    pub settings_missing: fn(&str) -> String,
    /// With the setting.
    pub settings_unknown: fn(&str) -> String,
    /// With the setting.
    pub settings_repeated: fn(&str) -> String,
    /// With the setting.
    pub settings_quotes: fn(&str) -> String,
    /// With the setting.
    pub settings_wrong: fn(&str) -> String,
    pub settings_second_loader: &'static str,
    /// With the version of Java that was found, and the one that the game needs.
    pub error_wrong_java: fn(u32, u32) -> String,
    /// With how much is free.
    pub error_low_memory: fn(&str) -> String,
    /// With the command, and the reason.
    pub error_command: fn(&str, &str) -> String,
    /// With the path, and the reason.
    pub error_broken_java: fn(&str, &str) -> String,
    /// With the file.
    pub error_no_picture: fn(&str) -> String,
    /// With the link.
    pub error_no_project: fn(&str) -> String,
    /// With the file.
    pub error_unknown_file: fn(&str) -> String,
    /// With the files.
    pub error_not_added: fn(&str) -> String,
    /// With the file.
    pub error_file_damaged: fn(&str) -> String,
    /// With the file.
    pub error_file_refused: fn(&str) -> String,
    pub error_runs_as_copy: &'static str,
    /// With the player.
    pub error_session_ended: fn(&str) -> String,
    /// With the name.
    pub error_name_taken: fn(&str) -> String,
    /// With the reason.
    pub error_upload: fn(&str) -> String,
    /// With the address.
    pub error_no_answer: fn(&str) -> String,
    pub error_no_loader: &'static str,
    pub error_no_world: &'static str,
    /// With the version of Minecraft, and the mod loader in brackets or nothing.
    pub error_pack_version: fn(&str, &str) -> String,
    pub error_no_modpack: &'static str,
    pub error_no_skin: &'static str,
    pub error_no_settings_file: &'static str,
    /// With the name.
    pub error_no_preset: fn(&str) -> String,
    pub error_busy: &'static str,
    /// With the folder.
    pub error_no_data: fn(&str) -> String,
    /// With the end of its log.
    pub error_server_failed: fn(&str) -> String,
    /// With the reason.
    pub error_forb_update: fn(&str) -> String,
    /// With the instance.
    pub error_in_trash: fn(&str) -> String,
    /// With the file, and what the malware is called.
    pub error_malware: fn(&str, &str) -> String,
    /// With the reason.
    pub error_signature: fn(&str) -> String,
    pub error_no_options: &'static str,
    pub error_empty_kit: &'static str,
    /// With the projects.
    pub error_kit_doesnt_fit: fn(&str) -> String,
    pub error_no_curseforge_key: &'static str,
    pub error_wrong_curseforge_key: &'static str,
    /// With the game's own words.
    pub crash_said: fn(&str) -> String,
    /// With the mod.
    pub crash_mod: fn(&str) -> String,
    pub crash_memory: &'static str,
    /// With the library.
    pub crash_library: fn(&str) -> String,
    /// With the mod.
    pub crash_old_java: fn(&str) -> String,
    /// With the mod, and what it needs.
    pub crash_missing: fn(&str, &str) -> String,
    /// With the mod, and what it needs.
    pub crash_other_version: fn(&str, &str) -> String,
    /// With both mods.
    pub crash_clash: fn(&str, &str) -> String,
    pub error_search_running: &'static str,
    pub error_no_mods_on: &'static str,
    /// With the link.
    pub error_no_collection: fn(&str) -> String,
    /// With the mod.
    pub crash_other_minecraft: fn(&str) -> String,
    pub error_too_many_changes: &'static str,
    /// With Minecraft's own words.
    pub error_minecraft_refused: fn(&str) -> String,
}
