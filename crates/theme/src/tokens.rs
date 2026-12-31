mod aliases;
mod callouts;
mod reader;
mod scale;

use css::{
    Color, ColorScheme, FontFamilies, FontWeight, Insets, LineHeight, RelativeLength, Shadows,
};
use serde::{Serialize, Serializer};

pub use aliases::Aliases;
pub use callouts::{Callout, CalloutType, CalloutTypes, Callouts};
pub use scale::{Primitive, Scale};

pub(crate) use aliases::{AliasSources, FOLLOWS};
pub(crate) use reader::Reader;

/// Token groups know the CSS variable of each of their fields.
pub(crate) trait TokenGroup {
    fn visit(&self, visit: &mut dyn FnMut(&str, String));
    fn read(&mut self, reader: &mut Reader<'_>);
    /// Takes the value of `other` for each token whose variable `keeps` is false for.
    fn follow(&mut self, other: &Self, keeps: &dyn Fn(&str) -> bool)
    where
        Self: Sized;
}

pub(crate) fn serialize_css<T: ToString, S: Serializer>(
    value: &T,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(&value.to_string())
}

macro_rules! token_groups {
    ($(
        $group:ident {
            $($field:ident: $type:ty = $variable:literal,)*
            $(..$nested:ident: $nested_type:ty,)*
        }
    )*) => {$(
        #[derive(Clone, Debug, PartialEq, serde::Serialize)]
        #[serde(rename_all = "camelCase")]
        pub struct $group {
            $(
                #[serde(serialize_with = "crate::tokens::serialize_css")]
                pub $field: $type,
            )*
            $(pub $nested: $nested_type,)*
        }

        impl $crate::tokens::TokenGroup for $group {
            fn visit(&self, visit: &mut dyn FnMut(&str, String)) {
                $(visit($variable, self.$field.to_string());)*
                $(self.$nested.visit(visit);)*
            }

            fn read(&mut self, reader: &mut $crate::tokens::Reader<'_>) {
                $(reader.read($variable, &mut self.$field);)*
                $(self.$nested.read(reader);)*
            }

            fn follow(&mut self, other: &Self, keeps: &dyn Fn(&str) -> bool) {
                $(if !keeps($variable) {
                    self.$field.clone_from(&other.$field);
                })*
                $(self.$nested.follow(&other.$nested, keeps);)*
            }
        }
    )*};
}
pub(crate) use token_groups;

/// Every design token, named as in `packages/theme`. Serializes to the same JSON shape.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Tokens {
    pub primitive: Primitive,
    pub semantic: Semantic,
    pub fonts: Fonts,
    pub typography: Typography,
    pub status: Status,
    pub component: Component,
    pub controls: Controls,
    pub tag: Tag,
    pub heading: Heading,
    pub markdown: Markdown,
    pub sizing: Sizing,
    pub layout: Layout,
    pub aliases: Aliases,
    #[serde(serialize_with = "serialize_scheme")]
    pub color_scheme: ColorScheme,
}

impl Tokens {
    fn groups(&self) -> [&dyn TokenGroup; 13] {
        [
            &self.primitive,
            &self.semantic,
            &self.fonts,
            &self.typography,
            &self.status,
            &self.component,
            &self.controls,
            &self.tag,
            &self.heading,
            &self.markdown,
            &self.sizing,
            &self.layout,
            &self.aliases,
        ]
    }

    fn groups_mut(&mut self) -> [&mut dyn TokenGroup; 13] {
        [
            &mut self.primitive,
            &mut self.semantic,
            &mut self.fonts,
            &mut self.typography,
            &mut self.status,
            &mut self.component,
            &mut self.controls,
            &mut self.tag,
            &mut self.heading,
            &mut self.markdown,
            &mut self.sizing,
            &mut self.layout,
            &mut self.aliases,
        ]
    }

    pub(crate) fn visit(&self, visit: &mut dyn FnMut(&str, String)) {
        for group in self.groups() {
            group.visit(visit);
        }
    }

    pub(crate) fn read(&mut self, reader: &mut Reader<'_>) {
        for group in self.groups_mut() {
            group.read(reader);
        }
    }
}

fn serialize_scheme<S: Serializer>(scheme: &ColorScheme, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(crate::scheme_name(*scheme))
}

token_groups! {
    Semantic {
        ..bg: Backgrounds,
        ..selection: Selection,
        ..text: Text,
        ..accent: Accent,
        ..link: Link,
        ..border: Border,
        ..syntax: Syntax,
    }

    Backgrounds {
        primary: Color = "--bg-primary",
        secondary: Color = "--bg-secondary",
        tertiary: Color = "--bg-tertiary",
        elevated: Color = "--bg-elevated",
        hover: Color = "--bg-hover",
        active: Color = "--bg-active",
        selected: Color = "--bg-selected",
        code: Color = "--bg-code",
        tag: Color = "--bg-tag",
    }

    Selection {
        background: Color = "--editor-selection-bg",
        search_match: Color = "--editor-search-match-bg",
        search_match_active: Color = "--editor-search-match-active-bg",
    }

    Text {
        primary: Color = "--text-primary",
        secondary: Color = "--text-secondary",
        muted: Color = "--text-muted",
        disabled: Color = "--text-disabled",
        placeholder: Color = "--text-placeholder",
        on_accent: Color = "--text-on-accent",
        caret: Color = "--caret-color",
    }

    Accent {
        default: Color = "--accent",
        hover: Color = "--accent-hover",
        active: Color = "--accent-active",
        subtle: Color = "--accent-subtle",
        border: Color = "--accent-border",
        text: Color = "--accent-text",
    }

    Link {
        default: Color = "--link",
        hover: Color = "--link-hover",
        broken: Color = "--link-broken",
    }

    Border {
        default: Color = "--border",
        subtle: Color = "--border-subtle",
        strong: Color = "--border-strong",
        focus: Color = "--border-focus",
    }

    Syntax {
        keyword: Color = "--syntax-keyword",
        string: Color = "--syntax-string",
        comment: Color = "--syntax-comment",
        number: Color = "--syntax-number",
        function: Color = "--syntax-function",
        r#type: Color = "--syntax-type",
        operator: Color = "--syntax-operator",
        property: Color = "--syntax-property",
        heading: Color = "--syntax-heading",
        meta: Color = "--syntax-meta",
    }

    Fonts {
        ui: FontFamilies = "--font-ui",
        editor: FontFamilies = "--font-editor",
        mono: FontFamilies = "--font-mono",
    }

    Typography {
        normal_weight: FontWeight = "--normal-weight",
        ..ui: UiTypography,
        ..editor: EditorTypography,
    }

    UiTypography {
        font_weight: FontWeight = "--ui-font-weight",
        line_height: LineHeight = "--ui-line-height",
    }

    EditorTypography {
        font_weight: FontWeight = "--editor-font-weight",
        line_height: LineHeight = "--editor-line-height",
    }

    Status {
        error: Color = "--status-error",
        error_bg: Color = "--error-bg",
        error_foreground: Color = "--status-error-foreground",
        error_border: Color = "--status-error-border",
        error_on_solid: Color = "--status-error-on-solid",
        success: Color = "--status-success",
        success_bg: Color = "--success-bg",
        success_foreground: Color = "--status-success-foreground",
        success_border: Color = "--status-success-border",
        success_on_solid: Color = "--status-success-on-solid",
        warning: Color = "--status-warning",
        warning_bg: Color = "--warning-bg",
        warning_foreground: Color = "--status-warning-foreground",
        warning_border: Color = "--status-warning-border",
        warning_on_solid: Color = "--status-warning-on-solid",
    }

    Component {
        btn_primary_bg: Color = "--btn-primary-bg",
        btn_primary_text: Color = "--btn-primary-text",
        btn_primary_hover: Color = "--btn-primary-hover",
        input_bg: Color = "--input-bg",
        input_border: Color = "--input-border",
        input_focus_ring: Color = "--input-focus-ring",
        menu_bg: Color = "--menu-bg",
        menu_border: Color = "--menu-border",
        menu_shadow: Shadows = "--menu-shadow",
        menu_hover: Color = "--menu-hover",
        modal_bg: Color = "--modal-bg",
        modal_border: Color = "--modal-border",
        modal_shadow: Shadows = "--modal-shadow",
        tooltip_bg: Color = "--tooltip-bg",
        tooltip_text: Color = "--tooltip-text",
        sidebar_bg: Color = "--sidebar-bg",
        sidebar_border: Color = "--sidebar-border",
        sidebar_guide: Color = "--sidebar-tree-guide",
        settings_group_bg: Color = "--settings-group-bg",
        settings_group_border: Color = "--settings-group-border",
        settings_group_divider: Color = "--settings-group-divider",
        tab_bg: Color = "--tab-bg",
        tab_active_bg: Color = "--tab-active-bg",
        tab_accent: Color = "--tab-accent",
        statusbar_bg: Color = "--statusbar-bg",
        statusbar_border: Color = "--statusbar-border",
        scrollbar_track: Color = "--scrollbar-track",
        scrollbar_thumb: Color = "--scrollbar-thumb",
        scrollbar_hover: Color = "--scrollbar-hover",
        shadow_raised: Shadows = "--shadow-raised",
        shadow_floating: Shadows = "--shadow-floating",
        shadow_overlay: Shadows = "--shadow-overlay",
        shadow_floating_pill: Shadows = "--shadow-floating-pill",
        shadow_primary: Shadows = "--shadow-primary",
    }

    Controls {
        surface_raised: Color = "--surface-raised",
        surface_raised_hover: Color = "--surface-raised-hover",
        hairline: Color = "--hairline",
        fill_quiet: Color = "--fill-quiet",
        fill_quiet_strong: Color = "--fill-quiet-strong",
        fill_selected: Color = "--fill-selected",
    }

    Tag {
        bg: Color = "--tag-bg",
        active_bg: Color = "--tag-active-bg",
        text: Color = "--tag-text",
        active_text: Color = "--tag-active-text",
        font_size: RelativeLength = "--tag-font-size",
        font_weight: FontWeight = "--tag-font-weight",
        border_radius: RelativeLength = "--tag-border-radius",
        padding: Insets = "--tag-padding",
    }

    Heading {
        font_weight: FontWeight = "--heading-font-weight",
        inline_title_margin_bottom: RelativeLength = "--inline-title-margin-bottom",
        h1_font_size: RelativeLength = "--h1-font-size",
        h2_font_size: RelativeLength = "--h2-font-size",
        h3_font_size: RelativeLength = "--h3-font-size",
        h4_font_size: RelativeLength = "--h4-font-size",
        h5_font_size: RelativeLength = "--h5-font-size",
        h6_font_size: RelativeLength = "--h6-font-size",
        h1_color: Color = "--h1-color",
        h2_color: Color = "--h2-color",
        h3_color: Color = "--h3-color",
        h4_color: Color = "--h4-color",
        h5_color: Color = "--h5-color",
        h6_color: Color = "--h6-color",
    }

    Markdown {
        content_width: RelativeLength = "--markdown-content-width",
        content_gutter: RelativeLength = "--markdown-content-gutter",
        block_radius: RelativeLength = "--markdown-block-radius",
        block_spacing: RelativeLength = "--markdown-block-spacing",
        code_font_family: FontFamilies = "--markdown-code-font-family",
        code_font_size: RelativeLength = "--markdown-code-font-size",
        inline_code_color: Color = "--markdown-inline-code-color",
        link_mark_color: Color = "--markdown-link-mark-color",
        highlight_color: Color = "--markdown-highlight-color",
        code_padding_inline: RelativeLength = "--markdown-code-padding-inline",
        code_padding_block: RelativeLength = "--markdown-code-padding-block",
        callout_padding_block: RelativeLength = "--markdown-callout-padding-block",
        callout_padding_inline_start: RelativeLength = "--markdown-callout-padding-inline-start",
        callout_padding_inline_end: RelativeLength = "--markdown-callout-padding-inline-end",
        ..callouts: Callouts,
    }

    Sizing {
        radius: RelativeLength = "--radius",
        ui_font_size: RelativeLength = "--ui-font-size",
        editor_font_size: RelativeLength = "--editor-font-size",
        editor_line_height: LineHeight = "--editor-line-height",
        editor_paragraph_spacing: RelativeLength = "--editor-paragraph-spacing",
    }

    Layout {
        settings_group_radius: RelativeLength = "--settings-group-radius",
        settings_row_height: RelativeLength = "--settings-row-height",
        settings_row_inset: RelativeLength = "--settings-row-inset",
        settings_row_inset_icon: RelativeLength = "--settings-row-inset-icon",
        settings_row_icon: RelativeLength = "--settings-row-icon",
        button_height_xs: RelativeLength = "--button-height-xs",
        button_height_sm: RelativeLength = "--button-height-sm",
        button_height_md: RelativeLength = "--button-height-md",
        button_height_lg: RelativeLength = "--button-height-lg",
        control_height_sm: RelativeLength = "--control-height-sm",
        control_height_md: RelativeLength = "--control-height-md",
        control_height_lg: RelativeLength = "--control-height-lg",
        input_height_md: RelativeLength = "--input-height-md",
        row_height: RelativeLength = "--row-height",
        row_radius: RelativeLength = "--row-radius",
        workspace_card_radius: RelativeLength = "--workspace-card-radius",
        workspace_card_shadow: Shadows = "--workspace-card-shadow",
        titlebar_height: RelativeLength = "--titlebar-height",
        scrollbar_width: RelativeLength = "--scrollbar-width",
        scrollbar_radius: RelativeLength = "--scrollbar-radius",
    }
}
