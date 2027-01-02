//! The settings of one plugin, as a page of the settings window. An Obsidian plugin draws its own,
//! and the app draws the fields of a Pitaya plugin.

use std::{ops::RangeInclusive, sync::Arc};

use dom_view::{DomView, Sizing};
use gpui::{
    AnyElement, App, AppContext, Context, Entity, EntityId, IntoElement, ParentElement, Point,
    Render, SharedString, Styled, Subscription, Task, WeakEntity, Window, anchored, deferred, div,
};
use language::{Text, tr};
use plugin_host::{Plugin, PluginId, Settings};
use serde::Deserialize;
use serde_json::{Map, Value};
use settings::Entry;
use settings_ui::{PageGroup, SettingsPage, SettingsRow, SettingsSection, VaultConfig};
use theme::parse_option_color;
use ui::{
    ColorWell, IconName, Label, PopUpButton, Slider, Stepper, Switch, TextField, TextFieldEvent,
    Tone, rems_from_px,
};

use crate::{
    page::{PageLayer, PagePlace},
    plugins::{PluginState, Plugins},
};

const COLOR_HINT: Text = tr!("Write a color such as #0a84ff");
const ANY_NUMBER: RangeInclusive<f64> = f64::MIN..=f64::MAX;

pub(crate) fn page_id(plugin: &PluginId) -> String {
    format!("plugin.{plugin}")
}

pub(crate) fn page(plugin: &PluginId, name: &str) -> SettingsPage {
    let entry = Entry {
        id: page_id(plugin).into(),
        section: tr!("Plugin").into(),
        label: name.into(),
        description: "".into(),
        keywords: vec!["plugin".into()],
    };
    let plugin = plugin.clone();
    SettingsPage::for_vault(
        page_id(&plugin),
        name.to_owned(),
        IconName::Puzzle,
        move |config, window, cx| {
            let plugin = plugin.clone();
            cx.new(|cx| PluginSettings::new(config, plugin, window, cx))
        },
    )
    .group(PageGroup::Extensions, None)
    .entries(move |_| vec![entry.clone()])
}

struct PluginSettings {
    plugins: Option<WeakEntity<Plugins>>,
    plugin: PluginId,
    /// The run of the plugin that the content is from.
    run: Option<u32>,
    content: Content,
    page: Option<Entity<PageLayer>>,
    opening: Task<()>,
    _subscriptions: Vec<Subscription>,
}

enum Content {
    Waiting,
    Message(String),
    Tab(Entity<DomView>),
    Fields(Vec<Field>),
}

struct Field {
    key: String,
    definition: Result<Definition, serde_json::Error>,
    value: Value,
    text: Option<Entity<TextField>>,
    /// Whether the text says no color, so that the plugin keeps the last one.
    is_invalid: bool,
}

impl Field {
    /// The value that a text means here. A color can be empty, for a plugin that has its own then.
    fn parse(&self, text: String) -> Option<Value> {
        let is_color = matches!(
            &self.definition,
            Ok(Definition {
                kind: FieldKind::Color { .. },
                ..
            })
        );
        if !is_color {
            return Some(text.into());
        }
        let text = text.trim();
        if text.is_empty() || self.value == *text {
            return Some(text.into());
        }
        parse_option_color(text).map(|color| color.to_string().into())
    }
}

#[derive(Deserialize)]
struct Definition {
    label: String,
    #[serde(default)]
    description: String,
    #[serde(flatten)]
    kind: FieldKind,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
enum FieldKind {
    Boolean,
    #[serde(alias = "folder-path")]
    Text {
        #[serde(default)]
        placeholder: String,
    },
    Color {
        #[serde(default)]
        placeholder: String,
    },
    Number(Limits),
    Slider(Limits),
    Select {
        options: Vec<Choice>,
    },
}

#[derive(Deserialize)]
struct Limits {
    min: Option<f64>,
    max: Option<f64>,
    step: Option<f64>,
}

impl Limits {
    /// The numbers to choose from, with `default` for an end that the plugin does not give.
    fn or(&self, default: RangeInclusive<f64>) -> RangeInclusive<f64> {
        let min = self.min.unwrap_or(*default.start());
        min..=self.max.unwrap_or(*default.end()).max(min)
    }
}

#[derive(Deserialize)]
struct Choice {
    value: String,
    label: String,
}

impl Plugins {
    /// The plugin when it runs, with the number of its run.
    fn answering(&self, id: &PluginId) -> Option<(u32, Arc<Plugin>)> {
        let running = self.running(id)?;
        let plugin = running.plugin.clone()?;
        (running.state == PluginState::Running).then_some((running.run, plugin))
    }

    /// A plugin has one settings tab, so a page that goes away must not close it for the next one.
    fn close_settings(&mut self, id: &PluginId, page: EntityId) {
        let Some(running) = self.running_mut(id) else {
            return;
        };
        if running.settings_page != Some(page) {
            return;
        }
        running.settings_page = None;
        if let Some(plugin) = &running.plugin {
            drop(plugin.close_settings());
        }
    }
}

impl PluginSettings {
    fn new(
        config: &Entity<VaultConfig>,
        plugin: PluginId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let plugins = Plugins::of_config(config, cx);
        let mut subscriptions = Vec::new();
        if let Some(plugins) = &plugins {
            subscriptions.push(cx.observe_in(plugins, window, |this, _, window, cx| {
                this.follow(window, cx);
            }));
        }
        let page = cx.entity_id();
        subscriptions.push(cx.on_release(move |this, cx| {
            this.leave_fields(cx);
            if let Some(plugins) = this.plugins() {
                plugins.update(cx, |plugins, _| plugins.close_settings(&this.plugin, page));
            }
        }));
        let layer = plugins.as_ref().map(|plugins| {
            let place = PagePlace::Settings(plugin.clone());
            cx.new(|cx| PageLayer::new(plugins, place, window, cx))
        });
        let mut this = Self {
            page: layer,
            plugins: plugins.map(|plugins| plugins.downgrade()),
            plugin,
            run: None,
            content: Content::Waiting,
            opening: Task::ready(()),
            _subscriptions: subscriptions,
        };
        this.follow(window, cx);
        this
    }

    fn plugins(&self) -> Option<Entity<Plugins>> {
        self.plugins.as_ref()?.upgrade()
    }

    /// Opens the settings of the run that there is now.
    fn follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let plugins = self.plugins();
        let answering = plugins
            .as_ref()
            .and_then(|plugins| plugins.read(cx).answering(&self.plugin));
        let run = answering.as_ref().map(|(run, _)| *run);
        if run.is_some() && run == self.run {
            return;
        }
        self.run = run;
        cx.notify();
        let (Some(plugins), Some((_, plugin))) = (plugins, answering) else {
            let state = self.plugins();
            let state = state.and_then(|all| all.read(cx).state(&self.plugin).cloned());
            self.opening = Task::ready(());
            self.content = match state {
                Some(PluginState::Failed(reason)) => {
                    Content::Message(tr!("The plugin stopped: {reason}"))
                }
                Some(_) => Content::Waiting,
                None => Content::Message(tr!("This plugin is off in this vault.").to_string()),
            };
            return;
        };
        let page = cx.entity_id();
        plugins.update(cx, |plugins, _| {
            if let Some(running) = plugins.running_mut(&self.plugin) {
                running.settings_page = Some(page);
            }
        });
        self.content = Content::Waiting;
        self.opening = cx.spawn_in(window, async move |this, cx| {
            let opened = plugin.open_settings().wait().await;
            let caught_up = plugins.read_with(cx, |plugins, _| plugins.caught_up());
            caught_up.await;
            this.update_in(cx, |this, window, cx| {
                this.content = match opened {
                    Ok(Some(settings)) => this.show(settings, window, cx),
                    Ok(None) => Content::Message(tr!("This plugin has no settings.").to_string()),
                    Err(error) => Content::Message(tr!("The settings did not open: {error}")),
                };
                cx.notify();
            })
            .ok();
        });
    }

    fn show(&self, settings: Settings, window: &mut Window, cx: &mut Context<Self>) -> Content {
        match settings {
            Settings::Tab { node } => {
                let shown = self.plugins().and_then(|plugins| {
                    let all = plugins.read(cx);
                    let document = all.document(&self.plugin)?.clone();
                    let resources = all.resources(&self.plugin)?;
                    let view = cx
                        .new(|cx| DomView::new(document, node, Sizing::Fit, resources, window, cx));
                    plugins.update(cx, |plugins, cx| plugins.shows(&self.plugin, &view, cx));
                    Some(view)
                });
                shown.map_or(Content::Waiting, Content::Tab)
            }
            Settings::Fields { schema, values } => {
                Content::Fields(Self::fields(schema, &values, window, cx))
            }
        }
    }

    fn fields(
        schema: Map<String, Value>,
        values: &Map<String, Value>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Field> {
        let fields = schema.into_iter().map(|(key, definition)| {
            let value = values.get(&key).or(definition.get("default"));
            let value = value.cloned().unwrap_or_default();
            let definition = serde_json::from_value(definition);
            let text = match &definition {
                Ok(Definition {
                    label,
                    kind: FieldKind::Text { placeholder } | FieldKind::Color { placeholder },
                    ..
                }) => {
                    let field = cx.new(|cx| {
                        let field = TextField::new(label.clone(), window, cx);
                        let mut field = field.placeholder(placeholder.clone());
                        field.set_text(value.as_str().unwrap_or_default(), cx);
                        field
                    });
                    Some(field)
                }
                _ => None,
            };
            Field {
                key,
                definition,
                value,
                text,
                is_invalid: false,
            }
        });
        let fields: Vec<_> = fields.collect();
        for field in &fields {
            if let Some(text) = &field.text {
                let key = field.key.clone();
                cx.subscribe(text, move |this, text, event, cx| {
                    let is_done =
                        matches!(event, TextFieldEvent::Submitted | TextFieldEvent::Blurred);
                    if is_done {
                        this.set_text(&key, text.read(cx).text(cx), cx);
                        cx.notify();
                    }
                })
                .detach();
            }
        }
        fields
    }

    /// Keeps the text of a field that the user is still in.
    fn leave_fields(&mut self, cx: &App) {
        let Content::Fields(fields) = &self.content else {
            return;
        };
        let texts = fields.iter().filter_map(|field| {
            let text = field.text.as_ref()?.read(cx).text(cx);
            Some((field.key.clone(), text))
        });
        for (key, text) in texts.collect::<Vec<_>>() {
            self.set_text(&key, text, cx);
        }
    }

    fn set_text(&mut self, key: &str, text: String, cx: &App) {
        let Content::Fields(fields) = &mut self.content else {
            return;
        };
        let Some(field) = fields.iter_mut().find(|field| field.key == key) else {
            return;
        };
        let value = field.parse(text);
        field.is_invalid = value.is_none();
        if let Some(value) = value {
            self.set(key, value, cx);
        }
    }

    fn set(&mut self, key: &str, value: Value, cx: &App) {
        let Content::Fields(fields) = &mut self.content else {
            return;
        };
        let Some(field) = fields.iter_mut().find(|field| field.key == key) else {
            return;
        };
        if field.value == value {
            return;
        }
        field.value = value;
        Self::keep(self.plugins.as_ref(), &self.plugin, key, &field.value, cx);
    }

    fn keep(
        plugins: Option<&WeakEntity<Plugins>>,
        id: &PluginId,
        key: &str,
        value: &Value,
        cx: &App,
    ) {
        let plugins = plugins.and_then(WeakEntity::upgrade);
        let answering = plugins.and_then(|plugins| plugins.read(cx).answering(id));
        let Some((_, plugin)) = answering else {
            return;
        };
        let saving = plugin.set_setting(key, value);
        let id = id.clone();
        cx.background_executor()
            .spawn(async move {
                if let Err(error) = saving.wait().await {
                    log::warn!("plugin {id} did not keep a setting: {error}");
                }
            })
            .detach();
    }

    fn color_well(
        &self,
        field: &Field,
        label: SharedString,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let color = field.value.as_str().and_then(parse_option_color);
        let (this, plugins) = (cx.weak_entity(), self.plugins.clone());
        let (plugin, key, text) = (self.plugin.clone(), field.key.clone(), field.text.clone());
        let id = SharedString::from(format!("{key}.color"));
        ColorWell::new(id, label, color).on_change(move |color, cx| {
            let color = color.to_string();
            let shown = this.update(cx, |this, cx| {
                this.set_text(&key, color.clone(), cx);
                if let Some(text) = &text {
                    text.update(cx, |text, cx| text.set_text(&color, cx));
                }
                cx.notify();
            });
            if shown.is_err() {
                Self::keep(plugins.as_ref(), &plugin, &key, &color.into(), cx);
            }
        })
    }

    fn row(&self, field: &Field, cx: &Context<Self>) -> SettingsRow {
        let id = SharedString::from(field.key.clone());
        let definition = match &field.definition {
            Ok(definition) => definition,
            Err(error) => {
                let problem = tr!("This setting cannot be shown: {error}");
                return SettingsRow::new(id.clone(), id).problem(Some(problem));
            }
        };
        let label = SharedString::from(definition.label.clone());
        let this = cx.weak_entity();
        let key = field.key.clone();
        let set = move |value: Value, cx: &mut App| {
            this.update(cx, |this, cx| {
                this.set(&key, value, cx);
                cx.notify();
            })
            .ok();
        };
        let number = field.value.as_f64().unwrap_or_default();
        let control: AnyElement = match &definition.kind {
            FieldKind::Boolean => {
                Switch::new(id.clone(), label.clone(), field.value == Value::Bool(true))
                    .hide_label()
                    .on_toggle(move |is_on, _, cx| set(is_on.into(), cx))
                    .into_any_element()
            }
            FieldKind::Text { .. } => {
                let field = field.text.clone();
                div()
                    .w(rems_from_px(220.))
                    .children(field)
                    .into_any_element()
            }
            FieldKind::Color { .. } => {
                let text = div().w(rems_from_px(120.)).children(field.text.clone());
                div()
                    .flex()
                    .items_center()
                    .gap(rems_from_px(8.))
                    .child(self.color_well(field, label.clone(), cx))
                    .child(text)
                    .into_any_element()
            }
            FieldKind::Number(limits) => {
                Stepper::new(id.clone(), label.clone(), number, limits.or(ANY_NUMBER))
                    .step(limits.step.unwrap_or(1.0))
                    .on_change(move |value, _, cx| set(value.into(), cx))
                    .into_any_element()
            }
            FieldKind::Slider(limits) => {
                Slider::new(id.clone(), label.clone(), number, limits.or(0.0..=100.0))
                    .step(limits.step.unwrap_or(1.0))
                    .on_change(move |value, _, cx| set(value.into(), cx))
                    .into_any_element()
            }
            FieldKind::Select { options } => {
                let selected = field.value.as_str().unwrap_or_default();
                let selected = options.iter().position(|option| option.value == selected);
                let labels = options.iter().map(|option| option.label.clone().into());
                let labels: Vec<SharedString> = labels.collect();
                let values: Vec<_> = options.iter().map(|option| option.value.clone()).collect();
                PopUpButton::new(
                    id.clone(),
                    label.clone(),
                    labels,
                    selected.unwrap_or_default(),
                )
                .on_select(move |index, _, cx| {
                    if let Some(value) = values.get(index) {
                        set(value.clone().into(), cx);
                    }
                })
                .into_any_element()
            }
        };
        SettingsRow::new(id, label)
            .description(definition.description.clone())
            .problem(field.is_invalid.then_some(COLOR_HINT))
            .child(control)
    }
}

impl Render for PluginSettings {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = match &self.content {
            Content::Waiting => div().into_any_element(),
            Content::Message(text) => {
                let text = Label::new(text.clone()).tone(Tone::Muted);
                div().p(rems_from_px(10.)).child(text).into_any_element()
            }
            Content::Tab(view) => view.clone().into_any_element(),
            Content::Fields(fields) => {
                let rows = fields.iter().map(|field| self.row(field, cx));
                SettingsSection::untitled()
                    .children(rows)
                    .into_any_element()
            }
        };
        let page = self.page.clone().map(|page| {
            let window = window.viewport_size();
            let page = div().w(window.width).h(window.height).child(page);
            deferred(anchored().position(Point::default()).child(page))
        });
        div().w_full().child(content).children(page)
    }
}
