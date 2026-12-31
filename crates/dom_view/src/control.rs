//! Form controls and the parts of Obsidian's settings that are controls of ours.

use css::FromCss;
use editor::{Buffer, BufferEvent, EditKind, Editor, EditorEvent, EditorStyle, Selection};
use gpui::{
    AnyElement, App, AppContext, Context, Edges, ElementId, Entity, Focusable, InteractiveElement,
    IntoElement, ParentElement, Role, SharedString, StatefulInteractiveElement, Styled,
    Subscription, Window, div, prelude::FluentBuilder, px,
};
use plugin_host::{
    DomEvent,
    dom::{Document, Element, FieldSelection, NodeId},
};
use rustc_hash::FxHashMap;
use ui::{
    Checkbox, PopUpButton, ProgressBar, RadioButton, Slider, Switch, ThemeContext, pick_color,
};

use crate::{
    PluginDocument,
    style::{BoxStyle, TextStyle},
    view::DomView,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ControlKind {
    Switch,
    Checkbox,
    Radio,
    Slider,
    PopUp,
    Text {
        has_lines: bool,
    },
    /// `<input type="button">`, whose title is its value.
    Button,
    Color,
    Progress,
}

impl ControlKind {
    pub(crate) fn of(element: &Element) -> Option<Self> {
        Some(match &*element.tag {
            "div" if element.classes().any(|class| class == "checkbox-container") => Self::Switch,
            "select" => Self::PopUp,
            "textarea" => Self::Text { has_lines: true },
            "progress" | "meter" => Self::Progress,
            "input" => match element.attribute("type").unwrap_or("text") {
                "checkbox" => Self::Checkbox,
                "radio" => Self::Radio,
                "range" => Self::Slider,
                "button" | "submit" | "reset" | "image" | "file" => Self::Button,
                "color" => Self::Color,
                _ => Self::Text { has_lines: false },
            },
            _ => return None,
        })
    }
}

impl ControlKind {
    /// Whether it looks and behaves as the rest of the app whatever the sheets say, because it is
    /// one of the app's own controls.
    pub(crate) fn is_ours(self) -> bool {
        !matches!(self, Self::Text { .. } | Self::Button | Self::Color)
    }

    /// Whether the style decides over its width.
    pub(crate) fn is_flexible(self) -> bool {
        matches!(self, Self::Slider | Self::PopUp | Self::Progress)
    }
}

/// What the user sees of a `<select>`.
struct Choices {
    values: Vec<SharedString>,
    labels: Vec<SharedString>,
    selected: usize,
}

impl Choices {
    fn of(document: &Document, node: NodeId) -> Self {
        let mut choices = Self {
            values: Vec::new(),
            labels: Vec::new(),
            selected: 0,
        };
        let chosen = document
            .element(node)
            .and_then(|element| element.value.clone());
        for (id, _) in document.descendants(node) {
            let Some(option) = document
                .element(id)
                .filter(|element| &*element.tag == "option")
            else {
                continue;
            };
            let text = document.text_content(id);
            let label = option.attribute("label").unwrap_or_else(|| text.trim());
            let value = option.attribute("value").unwrap_or_else(|| text.trim());
            let is_chosen = match &chosen {
                Some(chosen) => **chosen == *value,
                None => option.attribute("selected").is_some(),
            };
            if is_chosen {
                choices.selected = choices.values.len();
            }
            choices.values.push(value.to_owned().into());
            choices.labels.push(label.to_owned().into());
        }
        choices
    }
}

/// The text that an element shows as the name of a control.
fn label(element: &Element) -> SharedString {
    ["aria-label", "title", "placeholder", "name"]
        .iter()
        .find_map(|name| element.attribute(name))
        .unwrap_or_default()
        .to_owned()
        .into()
}

fn number(element: &Element, name: &str) -> Option<f64> {
    element.attribute(name)?.trim().parse().ok()
}

/// What a control holds now.
pub(crate) fn value(element: &Element) -> &str {
    element
        .value
        .as_deref()
        .or_else(|| element.attribute("value"))
        .unwrap_or_default()
}

fn tell(
    kind: &str,
    node: NodeId,
    value: Option<String>,
    document: &Entity<PluginDocument>,
    cx: &mut App,
) {
    let mut event = DomEvent::new(kind, node);
    event.value = value;
    document.update(cx, |document, cx| document.send(event, cx));
}

/// Makes the control of ours that stands in for an element. Text fields are made by [`Fields`].
pub(crate) fn element(
    kind: ControlKind,
    node: NodeId,
    document: &Entity<PluginDocument>,
    color: Option<css::Color>,
    cx: &App,
) -> Option<AnyElement> {
    let handle = document.clone();
    let environment = document.read(cx).environment();
    let document = document.read(cx).document();
    let element = document.element(node)?;
    let is_disabled =
        element.control_state().disabled || element.classes().any(|class| class == "is-disabled");
    let id = ElementId::from(("dom-control", node.index()));
    let label = label(element);
    // The guest does what a click does to such an element and tells the plugin.
    let click = {
        let document = handle.clone();
        move |cx: &mut App| tell("click", node, None, &document, cx)
    };
    Some(match kind {
        ControlKind::Switch => {
            let is_on = element.classes().any(|class| class == "is-enabled");
            Switch::new(id, label, is_on)
                .hide_label()
                .disabled(is_disabled)
                .on_toggle(move |_, _, cx| click(cx))
                .into_any_element()
        }
        ControlKind::Checkbox => Checkbox::new(id, label, element.is_checked())
            .hide_label()
            .disabled(is_disabled)
            .on_toggle(move |_, _, cx| click(cx))
            .into_any_element(),
        ControlKind::Radio => RadioButton::new(id, label, element.is_checked())
            .hide_label()
            .disabled(is_disabled)
            .on_select(move |_, cx| click(cx))
            .into_any_element(),
        ControlKind::Slider => {
            let min = number(element, "min").unwrap_or(0.0);
            let max = number(element, "max").unwrap_or(100.0).max(min);
            let middle = min + (max - min) / 2.0;
            let value = value(element).trim().parse().unwrap_or(middle);
            Slider::new(id, label, value, min..=max)
                .step(number(element, "step").unwrap_or(1.0))
                .disabled(is_disabled)
                .on_change(move |value, _, cx| {
                    let value = value.to_string();
                    handle.update(cx, |document, cx| {
                        document.edit_value(node, value.clone(), None, cx);
                    });
                    tell("change", node, Some(value), &handle, cx);
                })
                .into_any_element()
        }
        ControlKind::PopUp => {
            let Choices {
                values,
                labels,
                selected,
            } = Choices::of(document, node);
            PopUpButton::new(id, label, labels, selected)
                .text_color(color.map(ui::hsla))
                .disabled(is_disabled)
                .on_select(move |index, _, cx| {
                    // The guest records which option is selected.
                    if let Some(value) = values.get(index) {
                        for kind in ["input", "change"] {
                            tell(kind, node, Some(value.to_string()), &handle, cx);
                        }
                    }
                })
                .into_any_element()
        }
        ControlKind::Progress => {
            let max = number(element, "max").unwrap_or(1.0).max(f64::EPSILON);
            let share = value(element).trim().parse().unwrap_or(0.0) / max;
            ProgressBar::new(id, label, share as f32).into_any_element()
        }
        ControlKind::Color => {
            let color =
                css::Color::from_css(value(element), &environment).unwrap_or(css::Color::BLACK);
            let well = div()
                .id(id)
                .size_full()
                .rounded(px(3.0))
                .bg(ui::hsla(color))
                .role(Role::ColorWell)
                .aria_label(label.clone());
            if is_disabled {
                return Some(well.into_any_element());
            }
            let document = handle.downgrade();
            well.tab_index(0)
                .on_click(move |_, window, cx| {
                    let document = document.clone();
                    let choose = move |color: css::Color, cx: &mut App| {
                        let Some(document) = document.upgrade() else {
                            return;
                        };
                        let color = css::Color { alpha: 1., ..color }.to_string();
                        document.update(cx, |document, cx| {
                            document.edit_value(node, color.clone(), None, cx);
                        });
                        tell("change", node, Some(color), &document, cx);
                    };
                    let label = if label.is_empty() {
                        "Color".into()
                    } else {
                        label.clone()
                    };
                    pick_color(label, Some(color), choose, window, cx);
                })
                .into_any_element()
        }
        ControlKind::Button | ControlKind::Text { .. } => return None,
    })
}

/// The editor of one text field, which stays while the element does.
struct Field {
    editor: Entity<Editor>,
    has_lines: bool,
    /// The text of the editor, as of the last edit that came through here.
    text: String,
    text_at_focus: String,
    _subscriptions: [Subscription; 2],
}

fn selection_of(editor: &Entity<Editor>, cx: &App) -> FieldSelection {
    let editor = editor.read(cx);
    let snapshot = editor.buffer().read(cx).snapshot();
    let range = editor.selections().primary().range();
    let [start, end] =
        [range.start, range.end].map(|offset| snapshot.offset_to_utf16(offset) as u32);
    FieldSelection(start, end)
}

#[derive(Default)]
pub(crate) struct Fields(FxHashMap<NodeId, Field>);

impl Fields {
    pub(crate) fn retain(&mut self, keep: impl Fn(NodeId) -> bool) {
        self.0.retain(|node, _| keep(*node));
    }

    pub(crate) fn editor(&self, node: NodeId) -> Option<&Entity<Editor>> {
        self.0.get(&node).map(|field| &field.editor)
    }

    pub(crate) fn is_one_line(&self, node: NodeId) -> bool {
        self.0.get(&node).is_some_and(|field| !field.has_lines)
    }

    /// The field that has the focus.
    pub(crate) fn focused(&self, window: &Window, cx: &App) -> Option<NodeId> {
        self.0.iter().find_map(|(node, field)| {
            let focus = field.editor.focus_handle(cx);
            focus.is_focused(window).then_some(*node)
        })
    }

    fn make(
        node: NodeId,
        text: &str,
        has_lines: bool,
        style: EditorStyle,
        window: &mut Window,
        cx: &mut Context<DomView>,
    ) -> Field {
        let buffer = cx.new(|_| Buffer::new(text));
        let editor = cx.new(|cx| {
            if has_lines {
                Editor::new(buffer.clone(), style, window, cx)
            } else {
                Editor::single_line(buffer.clone(), style, window, cx)
            }
        });
        let subscriptions = [
            cx.subscribe(&buffer, move |view, buffer, BufferEvent::Edited(_), cx| {
                let text = buffer.read(cx).snapshot().to_string();
                view.field_edited(node, text, cx);
            }),
            cx.subscribe(&editor, move |view, _, event, cx| match event {
                EditorEvent::Focused => view.field_focused(node, cx),
                EditorEvent::Blurred => view.field_blurred(node, cx),
                EditorEvent::SelectionsChanged => view.field_selected(node, cx),
                EditorEvent::ViewportChanged(_) => {}
            }),
        ];
        Field {
            editor,
            has_lines,
            text: text.to_owned(),
            text_at_focus: text.to_owned(),
            _subscriptions: subscriptions,
        }
    }

    /// What the field has selected, unless an edit is still to be told, which tells this too.
    pub(crate) fn selection(&self, node: NodeId, cx: &App) -> Option<FieldSelection> {
        let field = self.0.get(&node)?;
        let snapshot = field.editor.read(cx).buffer().read(cx).snapshot();
        (snapshot.to_string() == field.text).then(|| selection_of(&field.editor, cx))
    }

    /// Notes what the editor holds. The answer is whether the user changed it.
    pub(crate) fn edited(&mut self, node: NodeId, text: &str) -> bool {
        let Some(field) = self.0.get_mut(&node).filter(|field| field.text != text) else {
            return false;
        };
        text.clone_into(&mut field.text);
        true
    }

    pub(crate) fn focus_gained(&mut self, node: NodeId) {
        if let Some(field) = self.0.get_mut(&node) {
            field.text_at_focus.clone_from(&field.text);
        }
    }

    /// What the field holds, if the user changed it since it got the focus or this was asked.
    pub(crate) fn take_change(&mut self, node: NodeId) -> Option<String> {
        let field = self.0.get_mut(&node)?;
        (field.text_at_focus != field.text).then(|| {
            field.text_at_focus.clone_from(&field.text);
            field.text.clone()
        })
    }

    /// Makes the content of a text field, whose box the style sheets draw.
    pub(crate) fn element(
        &mut self,
        node: NodeId,
        has_lines: bool,
        element: &Element,
        styles: (&BoxStyle, Option<&BoxStyle>),
        window: &mut Window,
        cx: &mut Context<DomView>,
    ) -> AnyElement {
        let (style, placeholder_style) = styles;
        let value = value(element);
        let editor_style = editor_style(&style.text, cx);
        let field = self.0.entry(node).or_insert_with(|| {
            Self::make(node, value, has_lines, editor_style.clone(), window, cx)
        });
        if *field.editor.read(cx).style() != editor_style {
            field
                .editor
                .update(cx, |editor, cx| editor.set_style(editor_style, cx));
        }
        if field.text != value {
            // The buffer tells of the edit after this, and by then it is no news.
            value.clone_into(&mut field.text);
            value.clone_into(&mut field.text_at_focus);
            field.editor.update(cx, |editor, cx| {
                editor.select_all(cx);
                editor.insert(value, EditKind::Other, cx);
            });
        }
        let selection = element.selection;
        if selection != selection_of(&field.editor, cx) {
            let snapshot = field.editor.read(cx).buffer().read(cx).snapshot();
            let [start, end] = [selection.0, selection.1]
                .map(|offset| snapshot.offset_from_utf16(offset as usize));
            field.editor.update(cx, |editor, cx| {
                editor.set_selections(Selection::new(start, end), cx);
            });
        }
        let is_disabled = element.control_state().disabled;
        let is_read_only = is_disabled || element.attribute("readonly").is_some();
        let is_hidden = element.attribute("type") == Some("password")
            && !field.editor.focus_handle(cx).is_focused(window);
        field
            .editor
            .update(cx, |editor, _| editor.set_read_only(is_read_only));
        let line_height = px(line_height(&style.text));
        let line = |text: SharedString, style: &TextStyle| {
            div()
                .absolute()
                .inset_0()
                .overflow_hidden()
                .when(!has_lines, |line| line.whitespace_nowrap())
                .font(style.font.clone())
                .text_size(px(style.font_size))
                .line_height(line_height)
                .text_color(style.color)
                .child(text)
        };
        let is_empty = field.editor.read(cx).snapshot().is_empty();
        let placeholder = element
            .attribute("placeholder")
            .or_else(|| match element.attribute("type") {
                Some("date") => Some("YYYY-MM-DD"),
                Some("month") => Some("YYYY-MM"),
                Some("time") => Some("HH:MM"),
                _ => None,
            })
            .filter(|_| is_empty);
        let placeholder = placeholder.map(|placeholder| {
            let muted = TextStyle {
                color: cx.theme().colors.text_placeholder,
                ..(*style.text).clone()
            };
            let style = placeholder_style.map_or(&muted, |style| &*style.text);
            line(placeholder.to_owned().into(), style)
        });
        let bullets = is_hidden.then(|| {
            let count = field.editor.read(cx).snapshot().to_string().chars().count();
            line("\u{2022}".repeat(count).into(), &style.text)
        });
        let content = div()
            .relative()
            .w_full()
            .map(|content| {
                if has_lines {
                    content.h_full()
                } else {
                    content.h(line_height)
                }
            })
            .children(placeholder)
            .children(bullets)
            .when(!is_hidden, |content| content.child(field.editor.clone()));
        div()
            .size_full()
            .flex()
            .items_center()
            .child(content)
            .into_any_element()
    }
}

fn line_height(style: &TextStyle) -> f32 {
    match style.line_height {
        css::LineHeight::Normal => style.font_size * 1.3,
        css::LineHeight::Number(factor) => style.font_size * factor,
        css::LineHeight::Px(height) => height,
    }
}

fn editor_style(style: &TextStyle, cx: &App) -> EditorStyle {
    let colors = &cx.theme().colors;
    EditorStyle {
        text: gpui::TextStyle {
            color: style.color,
            font_family: style.font.family.clone(),
            font_fallbacks: style.font.fallbacks.clone(),
            font_features: style.font.features.clone(),
            font_weight: style.font.weight,
            font_style: style.font.style,
            font_size: px(style.font_size).into(),
            line_height: px(line_height(style)).into(),
            ..gpui::TextStyle::default()
        },
        caret: colors.caret,
        selection: colors.selection,
        padding: Edges::default(),
        ..EditorStyle::default()
    }
}

/// The size of the text of a field, from the attributes that say how much of it to show.
pub(crate) fn field_size(element: &Element, has_lines: bool, style: &TextStyle) -> (f32, f32) {
    let count = |name: &str, missing: f32| {
        let number = number(element, name).unwrap_or(0.0) as f32;
        if number >= 1.0 { number } else { missing }
    };
    let height = line_height(style);
    let character = style.font_size * 0.55;
    if has_lines {
        (count("cols", 20.0) * character, count("rows", 2.0) * height)
    } else {
        (count("size", 20.0) * character, height)
    }
}

/// The title of `<input type="button">`.
pub(crate) fn button_title(element: &Element) -> String {
    let title = value(element);
    match element.attribute("type") {
        _ if !title.is_empty() => title.to_owned(),
        Some("submit") => "Submit".to_owned(),
        Some("reset") => "Reset".to_owned(),
        Some("file") => "Choose File".to_owned(),
        _ => String::new(),
    }
}
