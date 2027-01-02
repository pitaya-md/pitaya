//! The look of the app: the theme with the user's settings in it, and how notes are drawn with it.

use std::{cell::RefCell, sync::Arc};

use gpui::{App, Entity, Global, Hsla, Pixels, Window, WindowAppearance};
use markdown_ui::MarkdownStyle;
use settings::{AppearanceSettings, ColorScheme, EditorSettings, TextWidth, WorkspaceMode};
use settings_ui::{DeviceConfig, InstalledTheme, VaultConfig, active_vault, is_dark, theme_for};
use theme::Hook;
use ui::{FontChoice, InstalledFonts, ThemeAssets, ThemeContext, has_picture};

/// The style of notes in every window. Views observe it and follow its changes.
pub(crate) struct NoteStyle {
    /// One for each way that the open vaults lay out their notes, made when it is needed.
    styles: RefCell<Vec<(Layout, Arc<MarkdownStyle>)>>,
    look: Option<Look>,
    /// What the user chose for headings and the names of notes.
    pub heading_font: Option<FontChoice>,
}

/// What the style of a note depends on besides the theme.
#[derive(PartialEq)]
struct Layout {
    settings: EditorSettings,
    header: Pixels,
    zoom: f32,
}

/// What the theme was made of.
#[derive(PartialEq)]
struct Look {
    appearance: AppearanceSettings,
    /// The community theme that the vault has and uses.
    theme: Option<InstalledTheme>,
    assets: Arc<ThemeAssets>,
    is_dark: bool,
}

impl Global for NoteStyle {}

/// How much wider wide text is than what the theme sets.
const WIDE: f32 = 1.636;
/// How many styles for a zoom are kept. A page that zooms goes through many, and uses one.
const MOST_ZOOMED: usize = 8;

impl NoteStyle {
    /// The style of the notes of a vault with these settings, which leave `header` free above their
    /// first line.
    pub fn get(settings: &EditorSettings, header: Pixels, cx: &App) -> Arc<MarkdownStyle> {
        Self::laid_out(settings, header, 1., cx)
    }

    /// The same for a page that shows text `zoom` times as large.
    pub fn zoomed(settings: &EditorSettings, zoom: f32, cx: &App) -> Arc<MarkdownStyle> {
        Self::laid_out(settings, Pixels::ZERO, zoom, cx)
    }

    fn laid_out(
        settings: &EditorSettings,
        header: Pixels,
        zoom: f32,
        cx: &App,
    ) -> Arc<MarkdownStyle> {
        let layout = Layout {
            settings: settings.clone(),
            header,
            zoom,
        };
        let this = cx.global::<Self>();
        let mut styles = this.styles.borrow_mut();
        let mut known = styles.iter();
        if let Some((_, style)) = known.find(|known| known.0 == layout) {
            return Arc::clone(style);
        }
        let theme = cx.theme().source();
        let style = match zoom {
            1. => MarkdownStyle::new(theme, cx),
            zoom => MarkdownStyle::zoomed(theme, zoom, cx),
        };
        let style = match &this.heading_font {
            Some(font) => style.with_heading_font(font),
            None => style,
        };
        let line_numbers = style.line_number_color();
        let style = Arc::new(style.with_editor_style(|style| {
            style.tab_size = settings.tab_size.get() as u8;
            style.wraps = settings.word_wrap;
            style.max_text_width = match settings.text_width {
                TextWidth::Comfortable => style.max_text_width,
                TextWidth::Wide => style.max_text_width.map(|width| width * WIDE),
                TextWidth::Full => None,
            };
            style.padding.top += header;
            if !has_own_page(cx) || shows_page_picture(cx) {
                style.background = gpui::transparent_black().into();
            }
            style.line_numbers = settings.show_line_numbers.then_some(line_numbers);
        }));
        let mut zoomed = (0..styles.len()).filter(|place| styles[*place].0.zoom != 1.);
        let oldest = zoomed.next();
        if let Some(oldest) = oldest.filter(|_| zoom != 1. && zoomed.count() + 1 >= MOST_ZOOMED) {
            styles.remove(oldest);
        }
        styles.push((layout, Arc::clone(&style)));
        style
    }

    fn renew(look: Option<Look>, cx: &mut App) {
        let heading_font = look.as_ref().and_then(|look| {
            let name = look.appearance.heading_font_family.name()?;
            Some(InstalledFonts::new(cx).named(name))
        });
        cx.set_global(Self {
            styles: RefCell::default(),
            look,
            heading_font,
        });
    }
}

pub(crate) fn init(cx: &mut App) {
    NoteStyle::renew(None, cx);
}

/// Shows the materials of the system only while the settings of this computer allow them. Does
/// nothing in an app without such settings.
pub(crate) fn follow_device(cx: &mut App) {
    if !cx.has_global::<DeviceConfig>() {
        return;
    }
    let allow = |cx: &mut App| {
        let is_allowed = DeviceConfig::get(cx).appearance.native_window_effects;
        native_ui::allow_material(is_allowed, cx);
    };
    allow(cx);
    let device = DeviceConfig::store(cx).clone();
    cx.observe(&device, move |_, cx| allow(cx)).detach();
}

/// Whether windows show only the note.
pub(crate) fn is_writing(cx: &App) -> bool {
    cx.has_global::<DeviceConfig>()
        && DeviceConfig::get(cx).appearance.workspace_mode == WorkspaceMode::Writing
}

pub(crate) fn toggle_writing_mode(cx: &mut App) {
    let mode = if is_writing(cx) {
        WorkspaceMode::Full
    } else {
        WorkspaceMode::Writing
    };
    let device = DeviceConfig::store(cx).clone();
    device.update(cx, |device, cx| {
        device.update(move |all| all.appearance.workspace_mode = mode, cx);
    });
}

/// Light or dark, in windows without a vault.
#[derive(Clone, Copy, Default)]
struct StartScheme(ColorScheme);

impl Global for StartScheme {}

/// Shows windows without a vault in this scheme, so that a person sees what they choose for the
/// vault that opens next. While they work in a vault, the app keeps the look of that one.
pub fn show_start_in(scheme: ColorScheme, window: &Window, cx: &mut App) {
    cx.set_global(StartScheme(scheme));
    if active_vault(cx).is_none() {
        apply(None, window.appearance(), cx);
    }
}

/// Gives the app the look that a vault asks for, or the default one without a vault. Does nothing
/// when it has that look already.
pub(crate) fn apply(vault: Option<&Entity<VaultConfig>>, window: WindowAppearance, cx: &mut App) {
    let shows_dark = |appearance: &AppearanceSettings| is_dark(appearance.color_scheme, window);
    let (appearance, theme, assets) = match vault {
        Some(vault) => {
            let vault = vault.read(cx);
            let appearance = &vault.settings.read(cx).get().appearance;
            let mut themes = vault.themes().iter();
            let theme = themes.find(|theme| theme.manifest.name == appearance.theme);
            let assets = theme.map(|theme| vault.theme_assets(theme, shows_dark(appearance)));
            let assets = assets.unwrap_or_default();
            (appearance.clone(), theme.cloned(), assets)
        }
        None => {
            let color_scheme = cx.try_global::<StartScheme>().copied();
            let appearance = AppearanceSettings {
                color_scheme: color_scheme.unwrap_or_default().0,
                ..AppearanceSettings::default()
            };
            (appearance, None, Arc::default())
        }
    };
    let follows_system = appearance.color_scheme == ColorScheme::System;
    let look = Look {
        is_dark: shows_dark(&appearance),
        appearance,
        theme,
        assets,
    };
    if cx.global::<NoteStyle>().look.as_ref() != Some(&look) {
        let theme = theme_for(&look.appearance, look.theme.as_slice(), look.is_dark);
        let appearance = &look.appearance;
        let chosen = [
            &appearance.ui_font_family,
            &appearance.editor_font_family,
            &appearance.heading_font_family,
        ];
        let chosen = chosen.into_iter().filter_map(|font| font.name());
        let chosen: Vec<&str> = chosen.map(AsRef::as_ref).collect();
        ui::use_theme_assets(&look.assets, &chosen, cx);
        ui::set_theme(Arc::new(theme), cx);
        NoteStyle::renew(Some(look), cx);
    }
    if follows_system {
        // Setting a theme fixes the appearance of the app, which then no longer follows the system.
        cx.set_window_appearance(None);
    }
}

/// The color of the page that notes are on, which everything next to the sidebar shares.
pub(crate) fn page_color(cx: &App) -> Hsla {
    if shows_main(cx) {
        return ui::hsla(cx.theme().source().tokens.semantic.bg.primary);
    }
    let note = NoteStyle::get(&EditorSettings::default(), Pixels::ZERO, cx);
    note.page_color()
}

/// Whether the theme gives this part of the window a background of its own.
pub(crate) fn paints(hook: Hook, cx: &App) -> bool {
    let style = cx.theme().hook(hook);
    style.is_some_and(|style| style.rest.background.is_some()) || has_picture(hook, cx)
}

/// Whether the picture behind the whole window is what this part of it shows.
pub(crate) fn shows_window_picture(hook: Hook, cx: &App) -> bool {
    has_picture(Hook::AppShell, cx) && !paints(hook, cx)
}

/// Whether what the theme sets on the main area is the background of the notes in it.
pub(crate) fn shows_main(cx: &App) -> bool {
    (paints(Hook::AppMain, cx) || has_picture(Hook::AppShell, cx))
        && !paints(Hook::MarkdownSurface, cx)
        && !paints(Hook::ReadingViewContent, cx)
}

/// Whether notes need a background besides the one of the main area, whose corners are round.
pub(crate) fn has_own_page(cx: &App) -> bool {
    let is_behind = paints(Hook::AppMain, cx) || has_picture(Hook::AppShell, cx);
    paints(Hook::ReadingViewContent, cx) || is_behind && paints(Hook::MarkdownSurface, cx)
}

/// Whether a picture of its own is behind each note.
pub(crate) fn shows_page_picture(cx: &App) -> bool {
    has_picture(Hook::MarkdownSurface, cx) && !paints(Hook::ReadingViewContent, cx)
}

/// The size of the text in notes, in pixels.
pub(crate) fn note_font_size(cx: &App) -> f32 {
    const BASE: f32 = 16.;
    let size = cx.theme().source().tokens.sizing.editor_font_size;
    let size = size.resolve(BASE);
    size.px + size.percent / 100. * BASE
}
