use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
    sync::Arc,
};

use gpui::{App, Global, SharedString};
use picture_files::PictureFile;
use theme::{IconPlace, Theme, ThemeFile, ThemeIcon};

use crate::{IconShape, theme_pictures};

/// The files that a theme brings, checked and ready to use.
#[derive(Debug, Default, PartialEq)]
pub struct ThemeAssets {
    pub fonts: Vec<ThemeFontFamily>,
    /// Each is an SVG with nothing but shapes.
    pub icons: HashMap<ThemeFile, Arc<[u8]>>,
    pub pictures: HashMap<ThemeFile, PictureFile>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct ThemeFontFamily {
    /// What the theme calls it.
    pub name: String,
    /// What its files call it. No other font has this name, so that families of the same name in
    /// different themes stay apart. It starts with [`THEME_FONT`].
    pub known_as: SharedString,
    pub files: Vec<Vec<u8>>,
}

/// How the names of fonts from themes start, which no one chooses by hand.
pub const THEME_FONT: &str = "Pitaya theme font ";

/// The families that the theme in use brings, and what has been loaded since the app started. The
/// system cannot forget a font, but nothing uses those of another theme.
#[derive(Default)]
struct LoadedFonts {
    in_use: HashMap<String, SharedString>,
    loaded: HashSet<SharedString>,
}

impl Global for LoadedFonts {}

/// The icons of the theme in use.
#[derive(Default)]
struct LoadedIcons(HashMap<ThemeFile, Arc<[u8]>>);

impl Global for LoadedIcons {}

impl ThemeAssets {
    /// The fonts that the theme gets. The computer has the fonts `installed`.
    fn usable_fonts(
        &self,
        chosen: &[&str],
        installed: &[String],
    ) -> impl Iterator<Item = &ThemeFontFamily> {
        self.fonts.iter().filter(|family| {
            let is_same = |name: &str| name.to_lowercase() == family.name.to_lowercase();
            let is_chosen = chosen.iter().any(|name| is_same(name));
            !is_chosen || !installed.iter().any(|name| is_same(name))
        })
    }
}

/// Lets the next theme use these files, and no longer those of the last one. A font that is in `chosen`
/// and on the computer stays the one of the computer.
pub fn use_theme_assets(assets: &ThemeAssets, chosen: &[&str], cx: &mut App) {
    cx.set_global(LoadedIcons(assets.icons.clone()));
    theme_pictures::use_pictures(&assets.pictures, cx);
    if assets.fonts.is_empty() && !cx.has_global::<LoadedFonts>() {
        return;
    }
    let system = cx.text_system().clone();
    let installed = match chosen {
        [] => Vec::new(),
        _ => system.all_font_names(),
    };
    let state = cx.default_global::<LoadedFonts>();
    state.in_use.clear();
    for family in assets.usable_fonts(chosen, &installed) {
        if state.loaded.insert(family.known_as.clone()) {
            // One at a time, because a system that refuses a font leaves out the ones after it.
            for file in &family.files {
                if let Err(error) = system.add_fonts(vec![Cow::Owned(file.clone())]) {
                    log::warn!("the font {} of the theme: {error}", family.name);
                }
            }
        }
        let name = family.name.to_lowercase();
        state.in_use.insert(name, family.known_as.clone());
    }
}

/// The icon that `theme`, which is in use, puts there. `None` leaves the one of the app, also when the
/// file is missing or damaged.
pub fn theme_icon(theme: &Theme, place: &IconPlace, cx: &App) -> Option<IconShape> {
    let own = |place: &IconPlace| match theme.icons.get(place)? {
        ThemeIcon::Named(icon) => Some(IconShape::Named(*icon)),
        ThemeIcon::File(file) => {
            let loaded = &cx.try_global::<LoadedIcons>()?.0;
            loaded.get(file).cloned().map(IconShape::Own)
        }
    };
    own(place).or_else(|| own(&place.stand_in()?))
}

/// By lowercase name.
pub(crate) fn families_in_use(cx: &App) -> HashMap<String, SharedString> {
    let state = cx.try_global::<LoadedFonts>();
    state.map(|state| state.in_use.clone()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_font_that_the_person_chose_and_has_is_not_replaced() {
        let family = |name: &str| ThemeFontFamily {
            name: name.to_owned(),
            known_as: format!("{THEME_FONT}{name}").into(),
            files: Vec::new(),
        };
        let assets = ThemeAssets {
            fonts: vec![family("inter"), family("lora")],
            ..ThemeAssets::default()
        };
        let installed = ["Inter".to_owned(), "Lora".to_owned()];
        let usable = |chosen: &[&str], installed: &[String]| -> Vec<_> {
            let usable = assets.usable_fonts(chosen, installed);
            usable.map(|family| family.name.clone()).collect()
        };
        assert_eq!(usable(&["Inter"], &installed), ["lora"]);
        assert_eq!(usable(&["Other"], &installed), ["inter", "lora"]);
        assert_eq!(usable(&["Inter"], &installed[1..]), ["inter", "lora"]);
    }
}
