//! The types of callouts that plugins declare.

use std::sync::Arc;

use css::{Color, ColorScheme, Environment, FromCss};
use gpui::{App, AppContext, Context, Entity, Subscription, Window};
use indexmap::IndexMap;
use markdown::callout_names;
use serde::Deserialize;
use serde_json::Value;
use theme::{CalloutType, CalloutTypes, Theme};
use ui::ThemeContext;
use workspace::{OpenVault, ShownNote};

use crate::{plugins::Plugins, wording::shown_name};

const MOST_ALIASES: usize = 20;

/// A type as a plugin writes it. Its colors can be variables of the theme.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DeclaredCallout {
    #[serde(rename = "type")]
    name: String,
    #[serde(default)]
    aliases: Vec<String>,
    label: Option<String>,
    color: Option<String>,
    background_color: Option<String>,
}

impl DeclaredCallout {
    /// Leaves out what is no type.
    pub(crate) fn all(declared: &Value) -> Vec<Self> {
        let declared = declared.as_array().into_iter().flatten();
        let read = declared.filter_map(|callout| {
            Self::deserialize(callout)
                .inspect_err(|error| log::warn!("a type of callout is left out: {error}"))
                .ok()
        });
        read.collect()
    }
}

fn title(label: &str) -> Option<Box<str>> {
    let title = shown_name(label);
    (!title.is_empty()).then(|| title.into())
}

/// The name as a note has it between the brackets.
fn normalized(name: &str) -> Option<Box<str>> {
    let name = name.trim().to_lowercase();
    let is_allowed = |it: char| it.is_ascii_alphanumeric() || it == '-' || it == '_';
    let parts = name.split(|it| !is_allowed(it));
    let mut name = String::new();
    for part in parts.filter(|part| !part.is_empty()) {
        if !name.is_empty() {
            name.push('-');
        }
        name.push_str(part);
    }
    (!name.is_empty()).then(|| name.into())
}

struct Colors {
    variables: IndexMap<String, String>,
    environment: Environment,
}

impl Colors {
    fn read(&self, written: Option<&str>) -> Option<Color> {
        let written = written?.trim();
        let name = written
            .strip_prefix("var(")
            .and_then(|it| it.strip_suffix(')'));
        let value = match name {
            Some(name) => self.variables.get(name.trim()).map(String::as_str),
            None => Some(written),
        };
        let color = value.and_then(|value| Color::from_css(value, &self.environment));
        if color.is_none() {
            log::warn!("a callout of a plugin has a color that is none: {written}");
        }
        color
    }
}

/// Puts the declarations together. A later one changes what those before it say about its type, but
/// takes no name from another type.
fn callout_types(declared: &[DeclaredCallout], theme: &Theme) -> CalloutTypes {
    let mut types = CalloutTypes::new();
    if declared.is_empty() {
        return types;
    }
    let color_scheme = if theme.is_dark {
        ColorScheme::Dark
    } else {
        ColorScheme::Light
    };
    let colors = Colors {
        variables: theme.css_variables(),
        environment: Environment {
            viewport_width: 0.,
            viewport_height: 0.,
            color_scheme,
            font_size: 16.,
        },
    };
    for declared in declared {
        let Some(written) = normalized(&declared.name) else {
            log::warn!("a callout of a plugin has no name");
            continue;
        };
        let built_in = callout_names(&written).unwrap_or_default();
        let known = types.get(&written).cloned();
        let mut own = known.unwrap_or_else(|| CalloutType {
            name: built_in.first().map_or(written, |name| (*name).into()),
            ..CalloutType::default()
        });
        own.label = declared.label.as_deref().and_then(title).or(own.label);
        own.color = colors.read(declared.color.as_deref()).or(own.color);
        let ground = colors.read(declared.background_color.as_deref());
        own.background_color = ground.or(own.background_color);

        let is_free = |name: &str| !types.contains_key(name) && callout_names(name).is_none();
        let aliases = declared.aliases.iter().take(MOST_ALIASES);
        let aliases = aliases.filter_map(|name| normalized(name));
        let aliases: Vec<_> = aliases.filter(|name| is_free(name)).collect();
        for known in types.values_mut().filter(|known| known.name == own.name) {
            known.clone_from(&own);
        }
        let names = callout_names(&own.name).unwrap_or_default();
        let names = names.iter().map(|name| (*name).into());
        for name in names.chain([own.name.clone()]).chain(aliases) {
            types.insert(name, own.clone());
        }
    }
    types
}

/// The types that the plugins of a vault declare, with their colors in an exported note, which
/// always has the light theme.
pub fn exported_callouts(vault: &Entity<OpenVault>, cx: &mut App) -> CalloutTypes {
    let plugins = Plugins::of(vault, cx);
    let theme = Theme::builtin(ColorScheme::Light);
    callout_types(&plugins.read(cx).declared_callouts(), theme)
}

/// Shows the types in a note.
pub(crate) struct PluginCallouts {
    note: ShownNote,
    plugins: Entity<Plugins>,
    declared: Vec<DeclaredCallout>,
    _subscriptions: [Subscription; 2],
}

impl PluginCallouts {
    pub(crate) fn attach(note: ShownNote, _: &mut Window, cx: &mut App) -> Entity<Self> {
        let plugins = Plugins::of(&note.vault, cx);
        cx.new(|cx| {
            let subscriptions = [
                cx.observe(&plugins, |this: &mut Self, _, cx| {
                    let declared = this.plugins.read(cx).declared_callouts();
                    if declared != this.declared {
                        this.declared = declared;
                        this.show(cx);
                    }
                }),
                ui::observe_theme(cx, Self::show),
            ];
            let declared = plugins.read(cx).declared_callouts();
            let mut this = Self {
                note,
                plugins,
                declared,
                _subscriptions: subscriptions,
            };
            this.show(cx);
            this
        })
    }

    fn show(&mut self, cx: &mut Context<Self>) {
        let types = Arc::new(callout_types(&self.declared, cx.theme().source()));
        self.note
            .preview
            .update(cx, |preview, cx| preview.set_callout_types(types, cx));
    }
}
