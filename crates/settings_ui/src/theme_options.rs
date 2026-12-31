use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use css::ColorScheme;
use gpui::{
    AnyElement, App, AppContext, Context, Entity, IntoElement, ParentElement, Render, SharedString,
    Styled, Subscription, WeakEntity, Window, div, prelude::FluentBuilder,
};
use serde_json::Value;
use settings::{AppearanceSettings, Entry, VaultSettings};
use theme::{
    NumberOption, OptionChoices, OptionKind, OptionName, OptionValue, ThemeOption,
    parse_option_color,
};
use ui::{
    Button, ButtonVariant, ColorWell, Label, PopUpButton, Slider, Switch, Tone, rems_from_px,
};

use crate::{
    InstalledTheme, SettingsRow, SettingsSection, SettingsStore, VaultConfig, active_vault,
    form::Scrolled,
    is_dark,
    text_setting::{Form, TextSetting},
};

/// With more options than this, each group starts closed.
const MOST_OPEN: usize = 12;
/// Holds the options without a group when they are many.
const OTHERS: &str = "Other options";

/// What the person chose for the options of the theme that is on.
pub(crate) fn option_choices(appearance: &AppearanceSettings) -> OptionChoices {
    let choices = appearance.theme_options.get(&*appearance.theme);
    choices
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default()
}

/// Lets the search of the settings find the options of the theme that is on.
pub(crate) fn entries(cx: &App) -> Vec<Entry> {
    let Some(config) = active_vault(cx) else {
        return Vec::new();
    };
    let config = config.read(cx);
    let Some(theme) = active_theme(config, config.settings.read(cx).get()) else {
        return Vec::new();
    };
    let options = theme.manifest.options.iter().map(|option| Entry {
        id: row_id(&theme.manifest.name, option).as_ref().into(),
        section: option
            .group
            .clone()
            .unwrap_or_else(|| "Theme options".into()),
        label: option.name.clone(),
        description: option.description.clone().unwrap_or_default(),
        keywords: ["theme", "option"].map(Into::into).into(),
    });
    options.collect()
}

fn active_theme<'a>(
    config: &'a VaultConfig,
    settings: &VaultSettings,
) -> Option<&'a InstalledTheme> {
    let name = &settings.appearance.theme;
    let mut themes = config.themes().iter();
    themes.find(|theme| theme.manifest.name == *name)
}

fn row_id(theme: &str, option: &ThemeOption) -> SharedString {
    format!("appearance.option.{theme}.{}", option.id.as_str()).into()
}

/// One option of one theme, in the light or the dark look.
#[derive(Clone)]
struct Choice {
    theme: Arc<str>,
    option: Arc<ThemeOption>,
    scheme: ColorScheme,
}

impl Choice {
    fn value(&self, settings: &VaultSettings) -> OptionValue {
        let choices = settings.appearance.theme_options.get(&*self.theme);
        match choices.and_then(Value::as_object) {
            Some(choices) => self.option.value(choices, self.scheme),
            None => self.option.default_value(self.scheme),
        }
    }

    fn store(&self, settings: &mut VaultSettings, value: &OptionValue) {
        let themes = &mut settings.appearance.theme_options;
        let mut choices = match themes.remove(&*self.theme) {
            Some(Value::Object(choices)) => choices,
            _ => OptionChoices::new(),
        };
        self.option.choose(value, self.scheme, &mut choices);
        if !choices.is_empty() {
            themes.insert(self.theme.to_string(), Value::Object(choices));
        }
    }
}

impl Form for Choice {
    fn show(&self, settings: &VaultSettings) -> SharedString {
        match self.value(settings) {
            value if value == self.option.default_value(self.scheme) => SharedString::default(),
            OptionValue::Color(color) => color.to_string().into(),
            _ => SharedString::default(),
        }
    }

    fn set(&self, settings: &mut VaultSettings, text: &str) -> bool {
        let value = if text.is_empty() {
            Some(self.option.default_value(self.scheme))
        } else {
            parse_option_color(text).map(OptionValue::Color)
        };
        let is_valid = value.is_some();
        if let Some(value) = value {
            self.store(settings, &value);
        }
        is_valid
    }

    fn hint(&self) -> SharedString {
        "Write a color such as #0a84ff".into()
    }

    fn placeholder(&self) -> SharedString {
        match self.option.default_value(self.scheme) {
            OptionValue::Color(color) => color.to_string().into(),
            _ => SharedString::default(),
        }
    }
}

/// The options that the theme in use offers. It shows nothing for a theme without options.
pub(crate) struct ThemeOptions {
    config: WeakEntity<VaultConfig>,
    settings: Entity<SettingsStore<VaultSettings>>,
    shown: Option<Shown>,
    open: HashSet<Arc<str>>,
    found: Option<SharedString>,
    _subscriptions: [Subscription; 2],
}

struct Shown {
    theme: Arc<str>,
    title: SharedString,
    scheme: ColorScheme,
    options: Vec<Arc<ThemeOption>>,
    colors: HashMap<OptionName, Entity<TextSetting<Choice>>>,
}

type Group<'a> = (Option<Arc<str>>, Vec<&'a Arc<ThemeOption>>);

impl Shown {
    fn is_of(&self, theme: &InstalledTheme, scheme: ColorScheme) -> bool {
        self.theme == theme.manifest.name
            && self.scheme == scheme
            && self
                .options
                .iter()
                .map(|option| &**option)
                .eq(&theme.manifest.options)
    }

    fn choice(&self, option: &Arc<ThemeOption>) -> Choice {
        Choice {
            theme: self.theme.clone(),
            option: option.clone(),
            scheme: self.scheme,
        }
    }

    fn group_of(&self, option: &ThemeOption) -> Option<Arc<str>> {
        let others = self.options.iter().filter(|option| option.group.is_none());
        let has_many = others.count() > MOST_OPEN;
        let group = option.group.clone();
        group.or_else(|| has_many.then(|| OTHERS.into()))
    }

    /// The options by group, in the order of the theme. Those without a group come first.
    fn groups(&self) -> Vec<Group<'_>> {
        let mut groups: Vec<Group> = vec![(None, Vec::new())];
        for option in &self.options {
            let own = self.group_of(option);
            match groups.iter_mut().find(|(group, _)| *group == own) {
                Some((_, options)) => options.push(option),
                None => groups.push((own, vec![option])),
            }
        }
        groups
    }
}

impl ThemeOptions {
    pub fn new(config: &Entity<VaultConfig>, cx: &mut Context<Self>) -> Self {
        let settings = config.read(cx).settings.clone();
        let subscriptions = [
            cx.observe(&settings, |_, _, cx| cx.notify()),
            cx.observe(config, |_, _, cx| cx.notify()),
        ];
        Self {
            config: config.downgrade(),
            settings,
            shown: None,
            open: HashSet::new(),
            found: None,
            _subscriptions: subscriptions,
        }
    }

    /// Follows the theme and the look that are on.
    fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let config = self.config.upgrade();
        let settings = self.settings.read(cx).get();
        let is_dark = is_dark(settings.appearance.color_scheme, window.appearance());
        let scheme = if is_dark {
            ColorScheme::Dark
        } else {
            ColorScheme::Light
        };
        let theme = config
            .as_ref()
            .and_then(|config| active_theme(config.read(cx), settings));
        let Some(theme) = theme.filter(|theme| !theme.manifest.options.is_empty()) else {
            self.shown = None;
            return;
        };
        if self
            .shown
            .as_ref()
            .is_some_and(|shown| shown.is_of(theme, scheme))
        {
            return;
        }
        let options = theme.manifest.options.iter().cloned().map(Arc::new);
        let mut shown = Shown {
            theme: theme.manifest.name.clone(),
            title: format!("{} Options", theme.manifest.display_name).into(),
            scheme,
            options: options.collect(),
            colors: HashMap::new(),
        };
        for option in &shown.options {
            if !matches!(option.kind, OptionKind::Color { .. }) {
                continue;
            }
            let form = shown.choice(option);
            let label = option.name.to_string();
            let setting = cx.new(|cx| {
                TextSetting::new(&self.settings, label, rems_from_px(110.), form, window, cx)
            });
            cx.observe(&setting, |_, _, cx| cx.notify()).detach();
            shown.colors.insert(option.id.clone(), setting);
        }
        self.shown = Some(shown);
    }

    /// Opens the group of the row that search found.
    fn follow_search(&mut self, cx: &App) {
        let found = cx.try_global::<Scrolled>();
        let found = found.and_then(|scrolled| scrolled.found.clone());
        if self.found == found {
            return;
        }
        self.found = found;
        let Some(shown) = &self.shown else {
            return;
        };
        let mut options = shown.options.iter();
        let option = options.find(|option| Some(row_id(&shown.theme, option)) == self.found);
        self.open
            .extend(option.and_then(|option| shown.group_of(option)));
    }

    fn choose(&self, choice: Choice, value: OptionValue, cx: &mut App) {
        self.settings.update(cx, |settings, cx| {
            settings.update(move |all| choice.store(all, &value), cx);
        });
    }

    fn row(&self, shown: &Shown, option: &Arc<ThemeOption>, cx: &Context<Self>) -> SettingsRow {
        let id = row_id(&shown.theme, option);
        let choice = shown.choice(option);
        let value = choice.value(self.settings.read(cx).get());
        let label = SharedString::from(option.name.to_string());
        let row = SettingsRow::new(id.clone(), label.clone())
            .when_some(option.description.as_deref(), |row, description| {
                row.description(description.to_owned())
            });
        let this = cx.weak_entity();
        let set = move |value, cx: &mut App| {
            let choice = choice.clone();
            this.update(cx, |this, cx| this.choose(choice, value, cx))
                .ok();
        };
        let (settings, choice) = (self.settings.downgrade(), shown.choice(option));
        let keep_color = move |color, cx: &mut App| {
            let choice = choice.clone();
            settings
                .update(cx, |settings, cx| {
                    let value = OptionValue::Color(color);
                    settings.update(move |all| choice.store(all, &value), cx);
                })
                .ok();
        };
        match (&option.kind, value) {
            (OptionKind::Toggle { .. }, OptionValue::Toggle(is_on)) => row.child(
                Switch::new(id, label, is_on)
                    .hide_label()
                    .on_toggle(move |is_on, _, cx| set(OptionValue::Toggle(is_on), cx)),
            ),
            (OptionKind::Select { choices, .. }, OptionValue::Select(value)) => {
                let labels = choices
                    .iter()
                    .map(|choice| SharedString::from(choice.name.to_string()));
                let selected = choices.iter().position(|choice| choice.value == value);
                let values: Vec<_> = choices.iter().map(|choice| choice.value.clone()).collect();
                row.child(
                    PopUpButton::new(id, label, labels, selected.unwrap_or_default()).on_select(
                        move |index, _, cx| {
                            if let Some(value) = values.get(index) {
                                set(OptionValue::Select(value.clone()), cx);
                            }
                        },
                    ),
                )
            }
            (OptionKind::Color { .. }, OptionValue::Color(color)) => {
                let field = shown.colors.get(&option.id);
                row.problem(field.and_then(|field| field.read(cx).problem()))
                    .child(ColorWell::new(id, label, Some(color)).on_change(keep_color))
                    .children(field.cloned())
            }
            (OptionKind::Number(number), OptionValue::Number(value)) => {
                let slider = Slider::new(id, label, value, number.min..=number.max)
                    .step(number.step)
                    .on_change(move |value, _, cx| set(OptionValue::Number(rounded(value)), cx));
                row.child(div().w(rems_from_px(160.)).child(slider))
                    .child(amount(value, number))
            }
            _ => row,
        }
    }

    fn reset_row(&self, theme: &Arc<str>, cx: &Context<Self>) -> SettingsRow {
        let settings = self.settings.read(cx).get();
        let has_choices = settings.appearance.theme_options.contains_key(&**theme);
        let theme = theme.clone();
        let reset = cx.listener(move |this, _, _, cx| {
            let theme = theme.clone();
            this.settings.update(cx, |settings, cx| {
                settings.update(
                    move |all| {
                        all.appearance.theme_options.remove(&*theme);
                    },
                    cx,
                );
            });
        });
        SettingsRow::new("appearance.reset-options", "Reset options")
            .description(
                "Goes back to what the theme does by itself, in the light and the dark look.",
            )
            .child(
                Button::new("reset-theme-options", "Reset")
                    .variant(ButtonVariant::Secondary)
                    .disabled(!has_choices)
                    .on_click(reset),
            )
    }

    fn group_row(&self, group: &Arc<str>, count: usize, cx: &Context<Self>) -> SettingsRow {
        let is_open = self.open.contains(group);
        let id = SharedString::from(format!("appearance.option-group.{group}"));
        let unit = if count == 1 { "option" } else { "options" };
        let toggle = {
            let group = group.clone();
            cx.listener(move |this, _, _, cx| {
                if !this.open.remove(&group) {
                    this.open.insert(group.clone());
                }
                cx.notify();
            })
        };
        SettingsRow::new(id.clone(), group.to_string())
            .description(format!("{count} {unit}"))
            .child(
                Button::new(id, if is_open { "Hide" } else { "Show" })
                    .variant(ButtonVariant::Secondary)
                    .discloses(is_open)
                    .on_click(toggle),
            )
    }

    fn sections(&self, shown: &Shown, cx: &Context<Self>) -> Vec<SettingsSection> {
        let can_close = shown.options.len() > MOST_OPEN;
        let rows = |options: &[&Arc<ThemeOption>]| -> Vec<_> {
            let rows = options.iter().map(|option| self.row(shown, option, cx));
            rows.collect()
        };
        let sections = shown.groups().into_iter().map(|(group, options)| {
            let Some(group) = group else {
                let look = match shown.scheme {
                    ColorScheme::Light => "light",
                    ColorScheme::Dark => "dark",
                };
                let section = SettingsSection::new(shown.title.clone())
                    .children(rows(&options))
                    .child(self.reset_row(&shown.theme, cx));
                return section.when(!shown.colors.is_empty(), |section| {
                    section.footer(format!(
                        "Colors are those of the {look} look. The other look has its own."
                    ))
                });
            };
            if !can_close {
                return SettingsSection::new(group.to_string()).children(rows(&options));
            }
            SettingsSection::untitled()
                .child(self.group_row(&group, options.len(), cx))
                .when(self.open.contains(&group), |section| {
                    section.children(rows(&options))
                })
        });
        sections.collect()
    }
}

/// A slider adds steps, and a sum such as 0.1 + 0.2 has many digits.
fn rounded(value: f64) -> f64 {
    (value * 1000.).round() / 1000.
}

fn amount(value: f64, number: &NumberOption) -> AnyElement {
    let unit = number.unit.as_str();
    let text = Label::new(format!("{value}{unit}")).tone(Tone::Secondary);
    div().w(rems_from_px(56.)).child(text).into_any_element()
}

impl Render for ThemeOptions {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.refresh(window, cx);
        self.follow_search(cx);
        let sections = self.shown.as_ref().map(|shown| self.sections(shown, cx));
        div()
            .flex()
            .flex_col()
            .gap(rems_from_px(20.))
            .when(sections.is_some(), |options| options.pt(rems_from_px(20.)))
            .children(sections.into_iter().flatten())
    }
}
