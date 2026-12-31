//! The building blocks of every page, e.g., cards, rows, buttons and text styles.

mod buttons;
mod instance;
mod layout;
mod shapes;
mod text;

pub(crate) use buttons::{
    CONTROL_HEIGHT, Chunk, automatic_or_own, choices, chunky, close_button, dropdown,
    explained_icon, header_button, icon_button, included_versions, loaders, main_button,
    main_button_if, menu_beside, named_slider, other_button, pressable, quiet_accent, search_field,
};
pub(crate) use instance::{
    FrameLook, flowers, flowers_of, head_corner, instance_tile, letter_tile, play_action, played,
    player_head, since, state_color, version, version_beside_name, worth_time,
};
pub(crate) use layout::{
    FORM_WIDTH, GAP, MARGIN, PAGE_MARGIN, checked_setting, columns, content_size, failed, field,
    fixed_page, group_arrow, header, is_wide, is_wide_for_text, list_row, loaded, memory_slider,
    narrow, page, row, setting, two_lines,
};
pub(crate) use shapes::{
    NOTICE_STEP, STEP, blocks, card, dot, glow, notice, stepped, stepped_shadows, strip,
};
pub(crate) use text::{
    LOG_LINE_HEIGHT, facts, first_letter, first_line, heading, hint, log_box, log_text,
    log_text_box, name, note, paragraph, pixels, quiet, subtitle, title, tooltip,
};
// The tray mirrors its menu with it.
#[cfg(windows)]
pub(crate) use text::is_rtl;
