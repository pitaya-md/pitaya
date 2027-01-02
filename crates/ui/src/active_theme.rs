use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use css::{ColorScheme, FontFamilies, FontFamily, GenericFamily, RelativeLength, Value};
use gpui::{
    App, BoxShadow, Context, DefiniteLength, FontFallbacks, FontWeight, Global, Hsla,
    InteractiveElement, Pixels, Refineable, SharedString, Styled, Subscription, WindowAppearance,
    px,
};
use indexmap::IndexMap;
use native_ui::SidebarSize;
use native_ui::SystemSettings;
use theme::{FontFinder, FoundFont, Hook, HookState, Theme, Tokens};

use crate::emoji_font::EMOJI_FONT;
use crate::hook_style::{
    HookRefinement, SettingsGrounds, UnsupportedStyle, can_lock_out, font_weight, has_to_stay,
    hsla, is_exact, line_height, shadows,
};
use crate::theme_assets::{THEME_FONT, families_in_use};
use crate::theme_pictures;
use crate::visible::{make_readable, ring_on};
use crate::{button, card, list_row, menu, modal, popup, prompt, tab, text_field, toast, tree};

macro_rules! colors {
    ($($name:ident = $($path:ident).+;)*) => {
        /// The theme's colors that components draw with.
        #[derive(Clone, Debug, PartialEq)]
        pub struct Colors {
            $(pub $name: Hsla,)*
        }

        impl Colors {
            fn new(tokens: &Tokens) -> Self {
                Self {
                    $($name: hsla(tokens.$($path).+),)*
                }
            }
        }
    };
}

colors! {
    background = semantic.bg.primary;
    background_secondary = semantic.bg.secondary;
    background_elevated = semantic.bg.elevated;
    text = semantic.text.primary;
    text_secondary = semantic.text.secondary;
    text_muted = semantic.text.muted;
    text_disabled = semantic.text.disabled;
    text_placeholder = semantic.text.placeholder;
    text_on_accent = semantic.text.on_accent;
    accent = semantic.accent.default;
    caret = semantic.text.caret;
    accent_subtle = semantic.accent.subtle;
    accent_text = semantic.accent.text;
    selection = semantic.selection.background;
    search_match = semantic.selection.search_match;
    border = semantic.border.default;
    border_subtle = semantic.border.subtle;
    border_strong = semantic.border.strong;
    border_focus = semantic.border.focus;
    hairline = controls.hairline;
    surface_raised = controls.surface_raised;
    surface_raised_hover = controls.surface_raised_hover;
    fill_quiet = controls.fill_quiet;
    fill_quiet_strong = controls.fill_quiet_strong;
    fill_selected = controls.fill_selected;
    button_primary = component.btn_primary_bg;
    button_primary_hover = component.btn_primary_hover;
    button_primary_text = component.btn_primary_text;
    input = component.input_bg;
    input_border = component.input_border;
    menu = component.menu_bg;
    menu_border = component.menu_border;
    menu_hover = component.menu_hover;
    modal = component.modal_bg;
    modal_border = component.modal_border;
    tooltip = component.tooltip_bg;
    tooltip_text = component.tooltip_text;
    tag = tag.bg;
    tag_text = tag.text;
    settings_group = component.settings_group_bg;
    settings_group_border = component.settings_group_border;
    settings_group_divider = component.settings_group_divider;
    sidebar = component.sidebar_bg;
    sidebar_border = component.sidebar_border;
    sidebar_guide = component.sidebar_guide;
    tab_bar = component.tab_bg;
    tab_active = component.tab_active_bg;
    tab_accent = component.tab_accent;
    status_bar = component.statusbar_bg;
    status_bar_border = component.statusbar_border;
    scrollbar_track = component.scrollbar_track;
    scrollbar = component.scrollbar_thumb;
    scrollbar_hover = component.scrollbar_hover;
    error = status.error;
    error_subtle = status.error_bg;
    error_text = status.error_foreground;
    error_on_solid = status.error_on_solid;
    success = status.success;
    success_text = status.success_foreground;
    warning = status.warning;
    warning_text = status.warning_foreground;
    graph_text = aliases.graph_text;
    graph_line = aliases.graph_line;
    graph_node = aliases.graph_node;
    graph_node_unresolved = aliases.graph_node_unresolved;
    graph_node_focused = aliases.graph_node_focused;
    graph_node_tag = aliases.graph_node_tag;
    graph_node_attachment = aliases.graph_node_attachment;
}

macro_rules! metrics {
    ($($name:ident = $($path:ident).+;)*) => {
        /// The theme's sizes that components are laid out with.
        #[derive(Clone, Debug, PartialEq)]
        pub struct Metrics {
            $(pub $name: Pixels,)*
        }

        impl Metrics {
            fn new(tokens: &Tokens) -> Self {
                let font_size = ui_font_size(tokens);
                Self {
                    $($name: pixels(tokens.$($path).+, font_size),)*
                }
            }
        }
    };
}

metrics! {
    font_size = sizing.ui_font_size;
    radius = sizing.radius;
    row_height = layout.row_height;
    row_radius = layout.row_radius;
    control_height_mini = layout.button_height_xs;
    control_height_small = layout.button_height_sm;
    control_height = layout.button_height_md;
    control_height_large = layout.button_height_lg;
    card_radius = layout.workspace_card_radius;
    titlebar_height = layout.titlebar_height;
    scrollbar_width = layout.scrollbar_width;
    scrollbar_radius = layout.scrollbar_radius;
}

/// What percentages and `em` in sizes of the interface refer to.
const BROWSER_FONT_SIZE: f32 = 16.0;

fn ui_font_size(tokens: &Tokens) -> f32 {
    f32::from(pixels(tokens.sizing.ui_font_size, BROWSER_FONT_SIZE))
}

fn pixels(length: RelativeLength, font_size: f32) -> Pixels {
    let length = length.resolve(font_size);
    px(length.px + length.percent / 100.0 * font_size)
}

/// The rows of a sidebar.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SidebarRow {
    pub height: Pixels,
    pub text_size: Pixels,
}

impl SidebarRow {
    /// The size that the user chose for all sidebars makes the rows of the theme smaller or larger.
    fn new(metrics: &Metrics, size: SidebarSize) -> Self {
        let (height, text_size) = match size {
            SidebarSize::Small => (metrics.scaled(px(-4.0)), metrics.scaled(px(-2.0))),
            SidebarSize::Medium => (Pixels::ZERO, Pixels::ZERO),
            SidebarSize::Large => (metrics.scaled(px(6.0)), metrics.scaled(px(2.0))),
        };
        Self {
            height: metrics.row_height + height,
            text_size: metrics.font_size + text_size,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Elevations {
    pub(crate) raised: Vec<BoxShadow>,
    pub(crate) primary: Vec<BoxShadow>,
    pub(crate) menu: Vec<BoxShadow>,
    pub(crate) modal: Vec<BoxShadow>,
    pub(crate) card: Vec<BoxShadow>,
}

/// The first installed family of a theme's list, and those to look in for missing glyphs.
#[derive(Clone, Debug, PartialEq)]
pub struct FontChoice {
    pub family: SharedString,
    pub fallbacks: FontFallbacks,
}

pub trait ThemeFont: Styled {
    /// Sets the font of the text inside, with where to look for the glyphs that it lacks.
    fn theme_font(mut self, font: &FontChoice) -> Self {
        let text = self.text_style();
        text.font_family = Some(font.family.clone());
        text.font_fallbacks = Some(font.fallbacks.clone());
        self
    }
}

impl<E: Styled> ThemeFont for E {}

#[derive(Clone, Debug, PartialEq)]
pub struct Fonts {
    pub ui: FontChoice,
    pub editor: FontChoice,
    pub mono: FontChoice,
    pub ui_weight: FontWeight,
    pub ui_line_height: DefiniteLength,
}

/// GPUI's name for the system's interface font.
const SYSTEM_FONT: &str = ".SystemUIFont";
const MONOSPACE_FONT: &str = if cfg!(target_os = "macos") {
    "Menlo"
} else if cfg!(target_os = "windows") {
    "Consolas"
} else {
    "DejaVu Sans Mono"
};
const SERIF_FONT: &str = if cfg!(target_os = "macos") {
    "New York"
} else if cfg!(target_os = "windows") {
    "Georgia"
} else {
    "DejaVu Serif"
};

/// The interface fonts of the usual desktops, and then what most distributions have. Those without
/// an italic face come last.
const LINUX_FONTS: [&str; 9] = [
    "Adwaita Sans",
    "Ubuntu Sans",
    "Ubuntu",
    "Noto Sans",
    "Inter",
    "Open Sans",
    "DejaVu Sans",
    "Liberation Sans",
    "Cantarell",
];
const LINUX_MONOSPACE_FONTS: [&str; 6] = [
    "Adwaita Mono",
    "Ubuntu Sans Mono",
    "Ubuntu Mono",
    "DejaVu Sans Mono",
    "Liberation Mono",
    "Noto Sans Mono",
];

/// The fonts that a theme's lists of families can choose from.
pub struct InstalledFonts {
    names: HashSet<String>,
    /// The names in `names` of the families that the theme brings, by lowercase name.
    of_theme: HashMap<String, SharedString>,
}

impl InstalledFonts {
    pub fn new(cx: &App) -> Self {
        Self {
            names: cx.text_system().all_font_names().into_iter().collect(),
            of_theme: families_in_use(cx),
        }
    }

    /// The interface font of the system. GPUI knows it only on macOS and Windows. On Linux its name
    /// stands for a font that is seldom there, and then no text is bold or italic.
    fn system(&self) -> &'static str {
        if cfg!(target_os = "linux") {
            self.first_of(&LINUX_FONTS).unwrap_or(SYSTEM_FONT)
        } else {
            SYSTEM_FONT
        }
    }

    fn monospace(&self) -> &'static str {
        if cfg!(target_os = "linux") {
            self.first_of(&LINUX_MONOSPACE_FONTS)
                .unwrap_or(MONOSPACE_FONT)
        } else {
            MONOSPACE_FONT
        }
    }

    fn first_of(&self, names: &[&'static str]) -> Option<&'static str> {
        names
            .iter()
            .find(|name| self.names.contains(**name))
            .copied()
    }

    fn generic(&self, family: GenericFamily) -> &'static str {
        match family {
            GenericFamily::Monospace | GenericFamily::UiMonospace => self.monospace(),
            GenericFamily::Serif | GenericFamily::UiSerif => SERIF_FONT,
            GenericFamily::SansSerif
            | GenericFamily::SystemUi
            | GenericFamily::UiSansSerif
            | GenericFamily::UiRounded
            | GenericFamily::Cursive
            | GenericFamily::Fantasy => self.system(),
        }
    }

    fn of_theme(&self, name: &str) -> Option<&str> {
        let name = self.of_theme.get(&name.to_lowercase())?.as_ref();
        self.names.contains(name).then_some(name)
    }

    pub fn named(&self, name: &Arc<str>) -> FontChoice {
        self.choose(&FontFamilies::new(FontFamily::Named(name.clone()), []))
    }

    pub fn choose(&self, families: &FontFamilies) -> FontChoice {
        let system = self.system();
        let mut available = families.iter().filter_map(|family| match family {
            FontFamily::Generic(generic) => Some(self.generic(*generic)),
            FontFamily::Named(name) => match name.as_ref() {
                "-apple-system" | "BlinkMacSystemFont" => Some(system),
                name => self
                    .of_theme(name)
                    .or_else(|| self.names.contains(name).then_some(name)),
            },
        });
        let family = available.next().unwrap_or(system);
        let mut fallbacks: Vec<String> = Vec::new();
        // Windows and macOS look for these among their own fonts only.
        for name in available.filter(|name| !name.starts_with(THEME_FONT)) {
            if name != family && name != system && !fallbacks.iter().any(|known| known == name) {
                fallbacks.push(name.to_owned());
            }
        }
        // Before the fonts of the system, where one without colors can come first.
        fallbacks.extend(EMOJI_FONT.map(str::to_owned));
        FontChoice {
            family: family.to_owned().into(),
            fallbacks: FontFallbacks::from_fonts(fallbacks),
        }
    }
}

impl FontFinder for InstalledFonts {
    fn find(&self, families: &FontFamilies) -> FoundFont {
        let font = self.choose(families);
        FoundFont {
            family: font.family.into(),
            fallbacks: font.fallbacks.0,
        }
    }
}

/// The theme that every window shows, converted once to what GPUI draws with.
pub struct ActiveTheme {
    source: Arc<Theme>,
    /// The source as the settings of the system change it.
    shown: Theme,
    pub colors: Colors,
    pub metrics: Metrics,
    pub sidebar_row: SidebarRow,
    pub fonts: Fonts,
    pub(crate) elevations: Elevations,
    hooks: Vec<(Hook, HookRefinement)>,
    unsupported: Vec<UnsupportedStyle>,
}

impl ActiveTheme {
    fn new(source: Arc<Theme>, cx: &App) -> Self {
        let installed = InstalledFonts::new(cx);
        let system = native_ui::settings(cx);
        let shown = match system.increase_contrast {
            true => source.with_more_contrast(),
            false => source.as_ref().clone(),
        };
        let mut tokens = shown.tokens.clone();
        make_readable(&mut tokens);
        let tokens = &tokens;
        let mut unsupported = Vec::new();
        let grounds = SettingsGrounds::new(&source.hooks, tokens);
        let hooks = source
            .hooks
            .iter()
            .map(|(hook, style)| {
                let mut reject = |property, value: &Value| {
                    let style = UnsupportedStyle {
                        hook,
                        property,
                        value: value.to_string().into(),
                    };
                    if !unsupported.contains(&style) {
                        unsupported.push(style);
                    }
                };
                let mut refinement = HookRefinement::with_rejected(style, &installed, &mut reject);
                for (property, value) in style.properties(HookState::Rest).iter() {
                    let is_undrawn = matches!(value, Value::Gradient(gradient) if !hook.shows_gradient(gradient));
                    let is_no_picture =
                        matches!(value, Value::Url(_)) && source.picture(hook).is_none();
                    if can_lock_out(hook, property) || is_undrawn || is_no_picture {
                        reject(property, value);
                    }
                }
                if has_to_stay(hook) {
                    refinement = refinement.within_reach();
                }
                if is_exact(hook) {
                    refinement = refinement.without_padding();
                }
                for state in HookState::ALL {
                    for property in grounds.unreadable(hook, style, state) {
                        if let Some(value) = style.properties(state).get(property) {
                            reject(property, value);
                        }
                        refinement = refinement.without(property, state);
                    }
                }
                (hook, refinement)
            })
            .collect();
        let metrics = Metrics::new(tokens);
        let sidebar_row = SidebarRow::new(&metrics, system.sidebar_size);
        let mut colors = Colors::new(tokens);
        colors.border_focus = ring_on(colors.border_focus, colors.background);
        Self {
            colors,
            metrics,
            sidebar_row,
            fonts: Fonts {
                ui: installed.choose(&tokens.fonts.ui),
                editor: installed.choose(&tokens.fonts.editor),
                mono: installed.choose(&tokens.fonts.mono),
                ui_weight: font_weight(tokens.typography.ui.font_weight),
                ui_line_height: line_height(tokens.typography.ui.line_height),
            },
            elevations: Elevations {
                raised: shadows(&tokens.component.shadow_raised),
                primary: shadows(&tokens.component.shadow_primary),
                menu: shadows(&tokens.component.menu_shadow),
                modal: shadows(&tokens.component.modal_shadow),
                card: shadows(&tokens.layout.workspace_card_shadow),
            },
            hooks,
            unsupported,
            source,
            shown,
        }
    }

    /// The theme as [`set_theme`] got it, which is also what notes are drawn with.
    pub fn source(&self) -> &Arc<Theme> {
        &self.source
    }

    /// The CSS variables for the pages of plugins, so that they look like the controls here.
    pub fn css_variables(&self) -> IndexMap<String, String> {
        self.shown.css_variables()
    }

    pub fn is_dark(&self) -> bool {
        self.source.is_dark
    }

    /// What the theme sets on a hook, or `None` when it leaves the hook alone.
    pub fn hook(&self, hook: Hook) -> Option<&HookRefinement> {
        self.hooks
            .iter()
            .find(|(styled, _)| *styled == hook)
            .map(|(_, refinement)| refinement)
    }

    /// Puts what the theme sets on a hook at rest over the element's own style.
    pub fn refine<E: Styled>(&self, mut element: E, hook: Hook) -> E {
        if let Some(refinement) = self.hook(hook) {
            element.style().refine(&refinement.rest);
        }
        element
    }

    /// As [`refine`](Self::refine), for an element that the pointer can be on.
    pub fn refine_pointed<E: InteractiveElement + Styled>(&self, element: E, hook: Hook) -> E {
        let element = self.refine(element, hook);
        match self.hook(hook) {
            Some(refinement) if refinement.hover != refinement.rest => {
                element.hover(|_| refinement.hover.clone())
            }
            _ => element,
        }
    }

    /// The shadow around the card that holds the open notes.
    pub fn card_shadow(&self) -> &[BoxShadow] {
        &self.elevations.card
    }

    /// The shadow of what floats, such as a menu or a card that the mouse holds.
    pub fn menu_shadow(&self) -> &[BoxShadow] {
        &self.elevations.menu
    }

    /// The shadow of what lies over the content of a page.
    pub fn modal_shadow(&self) -> &[BoxShadow] {
        &self.elevations.modal
    }

    /// Declarations of the theme's hooks that have no effect here.
    pub fn unsupported(&self) -> &[UnsupportedStyle] {
        &self.unsupported
    }
}

/// The style of every component under one theme.
pub(crate) struct Styles {
    pub(crate) buttons: button::Styles,
    pub(crate) card: card::Styles,
    pub(crate) list_row: list_row::Styles,
    pub(crate) menu: menu::Styles,
    pub(crate) modal: modal::Styles,
    pub(crate) popup: popup::Styles,
    pub(crate) prompt: prompt::Styles,
    pub(crate) tab: tab::Styles,
    pub(crate) text_field: text_field::Styles,
    pub(crate) toast: toast::Styles,
    pub(crate) tree: tree::Styles,
}

impl Styles {
    fn new(theme: &ActiveTheme) -> Self {
        Self {
            buttons: button::Styles::new(theme),
            card: card::Styles::new(theme),
            list_row: list_row::Styles::new(theme),
            menu: menu::Styles::new(theme),
            modal: modal::Styles::new(theme),
            popup: popup::Styles::new(theme),
            prompt: prompt::Styles::new(theme),
            tab: tab::Styles::new(theme),
            text_field: text_field::Styles::new(theme),
            toast: toast::Styles::new(theme),
            tree: tree::Styles::new(theme),
        }
    }
}

struct GlobalTheme {
    theme: Rc<ActiveTheme>,
    styles: Rc<Styles>,
}

impl Global for GlobalTheme {}

pub trait ThemeContext {
    fn theme(&self) -> &Rc<ActiveTheme>;
}

impl ThemeContext for App {
    fn theme(&self) -> &Rc<ActiveTheme> {
        &self.global::<GlobalTheme>().theme
    }
}

/// Calls `on_change` after the theme or its colors changed.
pub fn observe_theme<T: 'static>(
    cx: &mut Context<T>,
    on_change: impl FnMut(&mut T, &mut Context<T>) + 'static,
) -> Subscription {
    cx.observe_global::<GlobalTheme>(on_change)
}

pub(crate) trait StylesContext {
    fn styles(&self) -> Rc<Styles>;
}

impl StylesContext for App {
    fn styles(&self) -> Rc<Styles> {
        self.global::<GlobalTheme>().styles.clone()
    }
}

/// Restyles every open window, including the parts that the system draws.
pub fn set_theme(theme: Arc<Theme>, cx: &mut App) {
    let appearance = if theme.is_dark {
        WindowAppearance::Dark
    } else {
        WindowAppearance::Light
    };
    cx.set_window_appearance(Some(appearance));
    restyle(theme, cx);
}

fn restyle(theme: Arc<Theme>, cx: &mut App) {
    let theme = ActiveTheme::new(theme, cx);
    let styles = Rc::new(Styles::new(&theme));
    cx.set_global(GlobalTheme {
        theme: Rc::new(theme),
        styles,
    });
    theme_pictures::follow_theme(cx);
    cx.refresh_windows();
}

pub(crate) fn init(cx: &mut App) {
    let scheme = match cx.window_appearance() {
        WindowAppearance::Dark | WindowAppearance::VibrantDark => ColorScheme::Dark,
        WindowAppearance::Light | WindowAppearance::VibrantLight => ColorScheme::Light,
    };
    set_theme(Arc::new(Theme::builtin(scheme).clone()), cx);
    cx.observe_global::<SystemSettings>(|cx| restyle(cx.theme().source().clone(), cx))
        .detach();
}
