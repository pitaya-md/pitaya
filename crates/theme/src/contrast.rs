use css::Color;

use crate::Theme;
use crate::tokens::{AliasSources, Aliases, TokenGroup};

/// How much of the text color fainter text keeps, in percent.
const FAINT_TEXT: f32 = 80.0;
const DISABLED_TEXT: f32 = 55.0;
const LINE: f32 = 60.0;

impl Theme {
    /// This theme for someone who asked the system for more contrast: fainter text and lines come
    /// closer to the color of the text, wherever a community theme does not set them itself.
    pub fn with_more_contrast(&self) -> Self {
        let mut tokens = self.tokens.clone();
        let (ink, page) = (tokens.semantic.text.primary, tokens.semantic.bg.primary);
        let faint = ink.mix(page, FAINT_TEXT);
        let line = ink.mix(Color::TRANSPARENT, LINE);

        let mut semantic = tokens.semantic.clone();
        semantic.text.secondary = faint;
        semantic.text.muted = faint;
        semantic.text.placeholder = faint;
        semantic.text.disabled = ink.mix(page, DISABLED_TEXT);
        semantic.border.default = line;
        semantic.border.subtle = line;
        semantic.border.strong = line;

        let mut component = tokens.component.clone();
        component.input_border = line;
        component.menu_border = line;
        component.modal_border = line;
        component.sidebar_border = line;
        component.sidebar_guide = line;
        component.statusbar_border = line;
        component.settings_group_divider = line;

        let mut controls = tokens.controls.clone();
        controls.hairline = line;

        let is_own = |variable: &str| self.own_variables.contains(variable);
        tokens.semantic.follow(&semantic, &is_own);
        tokens.component.follow(&component, &is_own);
        tokens.controls.follow(&controls, &is_own);
        let aliases = Aliases::from(AliasSources {
            semantic: &tokens.semantic,
            status: &tokens.status,
            component: &tokens.component,
        });
        tokens.aliases.follow(&aliases, &is_own);
        Self {
            tokens,
            ..self.clone()
        }
    }
}
