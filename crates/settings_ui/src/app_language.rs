use gpui::{App, Global};
use language::Language;
use settings::AppLanguage;

use crate::DeviceConfig;

/// Changes when the person chooses another language. Views draw themselves again then, and only what
/// is not a view, such as the menu bar, has to follow it.
pub struct LanguageInUse;

impl Global for LanguageInUse {}

/// Puts the app in the language of its settings, and follows them. Call it after
/// [`DeviceConfig::init`].
pub fn follow_language(cx: &mut App) {
    language::set_current(chosen(cx));
    let device = DeviceConfig::store(cx).clone();
    cx.observe(&device, |_, cx| {
        let chosen = chosen(cx);
        if chosen != language::current() {
            language::set_current(chosen);
            cx.set_global(LanguageInUse);
            cx.refresh_windows();
        }
    })
    .detach();
}

fn chosen(cx: &App) -> Language {
    match DeviceConfig::get(cx).general.language {
        AppLanguage::System => of_the_system(),
        AppLanguage::English => Language::English,
        AppLanguage::Portuguese => Language::Portuguese,
    }
}

/// The first language of the person that the app has.
fn of_the_system() -> Language {
    let mut tags = sys_locale::get_locales();
    tags.find_map(|tag| Language::from_tag(&tag))
        .unwrap_or_default()
}
