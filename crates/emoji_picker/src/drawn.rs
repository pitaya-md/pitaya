use emoji::{Emoji, Version};
use gpui::{App, Global, Window};
use ui::IconName;

/// The newest version of emoji that the fonts here can draw.
struct Newest(Version);

impl Global for Newest {}

/// Which emoji show here. A font from before the latest version of Unicode lacks some.
pub(crate) fn newest_here(window: &Window, cx: &mut App) -> Version {
    if let Some(newest) = cx.try_global::<Newest>() {
        return newest.0;
    }
    let mut samples: Vec<&Emoji> = Vec::new();
    for emoji in emoji::all(Version::LATEST) {
        let is_new = samples.iter().all(|known| known.version != emoji.version);
        if emoji.version >= Version::EVERYWHERE && is_new {
            samples.push(emoji);
        }
    }
    samples.sort_by_key(|emoji| emoji.version);
    let drawn = samples
        .into_iter()
        .take_while(|emoji| ui::draws_emoji(emoji.text, window));
    let newest = drawn
        .last()
        .map_or(Version::EVERYWHERE, |emoji| emoji.version);
    cx.set_global(Newest(newest));
    newest
}

pub(crate) fn icon(title: &str) -> IconName {
    match title {
        "Animals & Nature" => IconName::Paw,
        "Food & Drink" => IconName::Utensils,
        "Travel & Places" => IconName::Car,
        "Activities" => IconName::Dumbbell,
        "Objects" => IconName::Bulb,
        "Symbols" => IconName::Hash,
        "Flags" => IconName::Flag,
        _ => IconName::FaceSmile,
    }
}
