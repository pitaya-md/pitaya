//! Typed Pitaya theme tokens resolved from community CSS.

mod builtin;
mod callout_looks;
mod community;
mod contrast;
mod diagnostic;
mod files;
mod fonts;
mod hooks;
mod icons;
mod manifest;
mod options;
mod pictures;
mod text_look;
mod text_style;
mod tokens;

use std::collections::BTreeSet;
use std::sync::Arc;

use css::ColorScheme;
use indexmap::IndexMap;
use serde::Serialize;

pub use callout_looks::{CALLOUT_LOOKS, CalloutLook};
pub use community::{Resolved, resolve, resolve_with_options};
pub use diagnostic::{Diagnostic, Issue};

language::translations!();
pub(crate) use files::FileKind;
pub use files::{ThemeFile, ThemeFiles};
pub use fonts::ThemeFont;
pub use hooks::{Hook, HookState, HookStyle, HookStyles, Properties};
pub use icons::{IconPlace, ThemeIcon, ThemeIcons};
pub use manifest::{Colorschemes, Manifest, ManifestError, ManifestIssue, StylesheetPath};
pub use options::{
    MOST_OPTIONS, NumberOption, OptionChoice, OptionChoices, OptionIssue, OptionKind, OptionName,
    OptionStyles, OptionValue, ThemeOption, Unit, parse_option_color,
};
pub use pictures::{Picture, PictureFit};
pub use text_look::{TextLine, TextLook};
pub use text_style::{Align, FontFinder, FoundFont, LineLook, Slant, TextStyle, Undrawn};
pub use tokens::{
    Accent, Aliases, Backgrounds, Border, Callout, CalloutType, CalloutTypes, Callouts, Component,
    Controls, EditorTypography, Fonts, Heading, Layout, Link, Markdown, Primitive, Scale,
    Selection, Semantic, Sizing, Status, Syntax, Tag, Text, Tokens, Typography, UiTypography,
};

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Theme {
    pub name: Arc<str>,
    pub display_name: Arc<str>,
    pub is_dark: bool,
    pub tokens: Tokens,
    pub hooks: HookStyles,
    #[serde(skip)]
    pub icons: ThemeIcons,
    #[serde(skip)]
    pub(crate) pictures: Vec<(Hook, Picture)>,
    /// The CSS variables that a community stylesheet sets.
    #[serde(skip)]
    own_variables: Arc<BTreeSet<Box<str>>>,
}

impl Theme {
    /// Whether it is Paper or Ink as they come, and not a community theme.
    pub fn is_builtin(&self) -> bool {
        [ColorScheme::Light, ColorScheme::Dark]
            .iter()
            .any(|scheme| Self::builtin(*scheme).name == self.name)
    }

    /// What the theme puts behind everything in `hook`.
    pub fn picture(&self, hook: Hook) -> Option<&Picture> {
        let mut pictures = self.pictures.iter();
        let own = pictures.find(|(place, _)| *place == hook);
        own.map(|(_, picture)| picture)
    }

    /// The CSS variables that stylesheets of this theme see, with their values as CSS text.
    pub fn css_variables(&self) -> IndexMap<String, String> {
        let mut variables = IndexMap::new();
        self.tokens.visit(&mut |name, value| {
            variables.insert(name.to_owned(), value);
        });
        variables
    }
}

pub(crate) const fn scheme_name(scheme: ColorScheme) -> &'static str {
    match scheme {
        ColorScheme::Light => "light",
        ColorScheme::Dark => "dark",
    }
}
