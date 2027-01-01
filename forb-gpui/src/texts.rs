//! The language of the window.

use forb_core::Language;
use gpui_kit::{base::LayoutDirection, *};

pub(crate) use forb_texts::{Texts, name_of, system_language};

/// The language that the window shows.
struct CurrentLanguage(Language);

impl Global for CurrentLanguage {}

/// Everything Forb says, in the current language.
pub(crate) fn texts(cx: &App) -> &'static Texts {
    Texts::of(cx.global::<CurrentLanguage>().0)
}

/// Changes the language and the direction of every window.
pub(crate) fn set_language(language: Language, cx: &mut App) {
    cx.set_global(CurrentLanguage(language));
    let direction = match language {
        Language::Arabic => LayoutDirection::Rtl,
        Language::English | Language::German => LayoutDirection::Ltr,
    };
    direction.set_global(cx);
    cx.refresh_windows();
}
