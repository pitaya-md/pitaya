use editor::actions::{InsertNewline, KeepPrimarySelection};
use editor::{
    Buffer, BufferEvent, Decoration, DecorationSet, Editor, EditorEvent, EditorStyle, LayerId,
    MarkStyle, Selection,
};
use gpui::accesskit::{Action, ActionData};
use gpui::{
    AbsoluteLength, App, AppContext, Context, Div, Edges, Entity, EventEmitter, FocusHandle,
    Focusable, Hsla, InteractiveElement, IntoElement, ParentElement, Pixels, Refineable, Rems,
    Render, Role, SharedString, Stateful, StatefulInteractiveElement, StyleRefinement, Styled,
    Subscription, TextStyle, Window, div, prelude::FluentBuilder, px,
};
use language::tr;
use std::{ops::Range, sync::Arc};
use theme::Hook;

use crate::active_theme::StylesContext;
use crate::control::outline;
use crate::{
    ActiveTheme, ControlSize, Icon, IconName, IconSize, ThemeContext, observe_theme, rems_from_px,
};

const LINE_HEIGHT: Rems = rems_from_px(16.0);
/// Keeps the text clear of the round ends.
pub(crate) const FIELD_PADDING: Rems = rems_from_px(11.0);
const CARET_WIDTH: Pixels = px(2.0);
const CHIP_RADIUS: Pixels = px(8.0);
/// Less than half a space, so that two chips next to each other do not touch.
const CHIP_OUTSET: Pixels = px(1.5);

/// What every field for text lies on.
pub(crate) struct Styles {
    pub(crate) text: Hsla,
    rest: Look,
    hover: Option<Look>,
    focus: Look,
}

struct Look {
    surface: StyleRefinement,
    radius: Pixels,
    border: Pixels,
    border_color: Hsla,
}

impl Look {
    fn new(theme: &ActiveTheme, themed: Option<&StyleRefinement>) -> Self {
        let colors = &theme.colors;
        let mut radius = theme.metrics.control_height / 2.0;
        let mut surface = StyleRefinement::default()
            .bg(colors.input)
            .text_color(colors.text);
        surface.refine(&themed.cloned().unwrap_or_default());
        let absolute = |length: AbsoluteLength| length.to_pixels(theme.metrics.font_size);
        if let Some(corner) = surface.corner_radii.top_left {
            radius = absolute(corner);
        }
        let border = surface.border_widths.bottom.map_or(px(1.0), absolute);
        let border_color = surface.border_color.unwrap_or(colors.input_border);
        // The border is outside, so that it takes no room from the text.
        surface.border_widths = Default::default();
        Self {
            surface: surface.rounded(radius),
            radius,
            border,
            border_color,
        }
    }
}

const GROUP: &str = "text-field";

impl Styles {
    pub(crate) fn new(theme: &ActiveTheme) -> Self {
        let hook = theme.hook(Hook::Input);
        let rest = Look::new(theme, hook.map(|hook| &hook.rest));
        let hover = hook.filter(|hook| hook.hover != hook.rest);
        Self {
            text: rest.surface.text.color.unwrap_or(theme.colors.text),
            rest,
            hover: hover.map(|hook| Look::new(theme, Some(&hook.hover))),
            focus: Look::new(theme, hook.map(|hook| &hook.focus)),
        }
    }

    pub(crate) fn apply(
        &self,
        mut field: Stateful<Div>,
        is_focused: bool,
        theme: &ActiveTheme,
    ) -> Stateful<Div> {
        let look = if is_focused { &self.focus } else { &self.rest };
        let hover = self.hover.as_ref().filter(|_| !is_focused);
        field.style().refine(&look.surface);
        let border = outline(look.border, look.radius, look.border_color);
        field
            .relative()
            .group(GROUP)
            .child(border.when_some(hover, |border, hover| {
                border.group_hover(GROUP, |border| border.border_color(hover.border_color))
            }))
            .when_some(hover, |field, hover| field.hover(|_| hover.surface.clone()))
            .when(is_focused, |field| {
                field.child(outline(px(2.0), look.radius, theme.colors.border_focus))
            })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TextFieldEvent {
    /// The text is different, whoever changed it.
    Changed,
    /// The user pressed `enter`.
    Submitted,
    /// The user pressed `escape`. A search field first clears its text. The key also reaches what
    /// is around the field, so that it closes a popup or dialog.
    Cancelled,
    Blurred,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Text,
    Search,
    Command,
}

impl Kind {
    fn font_size(self, theme: &ActiveTheme) -> Pixels {
        match self {
            Self::Text | Self::Search => theme.metrics.font_size,
            Self::Command => theme.metrics.font_size + px(3.0),
        }
    }

    fn line_height(self) -> Rems {
        match self {
            Self::Text | Self::Search => LINE_HEIGHT,
            Self::Command => rems_from_px(24.0),
        }
    }
}

/// One line of text that the user edits.
///
/// It has the editor's input methods, selection, undo and keys. Giving it the focus other than by
/// a click selects its text, unless [`select`](Self::select) chose a part of it.
pub struct TextField {
    label: SharedString,
    placeholder: SharedString,
    kind: Kind,
    is_disabled: bool,
    is_bare: bool,
    size: ControlSize,
    keeps_text: bool,
    editor: Entity<Editor>,
    chips: Option<Chips>,
    _subscriptions: [Subscription; 2],
}

/// Finds the parts of a text that look like chips.
pub type FindChips = fn(&str) -> Vec<Range<usize>>;

struct Chips {
    find: FindChips,
    layer: LayerId,
    _theme_changes: Subscription,
}

impl TextField {
    /// `label` names the field to assistive technology.
    pub fn new(
        label: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::with_kind(Kind::Text, label, window, cx)
    }

    /// A field with a magnifying glass and a button that clears it.
    pub fn search(
        label: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::with_kind(Kind::Search, label, window, cx)
    }

    /// The field at the top of a palette, in larger letters and without a surface of its own.
    pub fn command(
        label: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::with_kind(Kind::Command, label, window, cx)
    }

    fn with_kind(
        kind: Kind,
        label: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let buffer = cx.new(|_| Buffer::new(""));
        let style = editor_style(kind, cx.theme(), cx.styles().text_field.text);
        let editor = cx.new(|cx| Editor::single_line(buffer.clone(), style, window, cx));
        let subscriptions = [
            cx.subscribe(&buffer, |this, _, BufferEvent::Edited(_), cx| {
                this.show_chips(cx);
                cx.emit(TextFieldEvent::Changed);
                cx.notify();
            }),
            cx.subscribe(&editor, |_, _, event, cx| match event {
                EditorEvent::Focused => cx.notify(),
                EditorEvent::Blurred => {
                    cx.emit(TextFieldEvent::Blurred);
                    cx.notify();
                }
                EditorEvent::SelectionsChanged | EditorEvent::ViewportChanged(_) => {}
            }),
        ];
        Self {
            label: label.into(),
            placeholder: SharedString::default(),
            kind,
            is_disabled: false,
            is_bare: false,
            size: ControlSize::default(),
            keeps_text: false,
            editor,
            chips: None,
            _subscriptions: subscriptions,
        }
    }

    /// What the field shows while it is empty.
    pub fn placeholder(mut self, placeholder: impl Into<SharedString>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = size;
        self
    }

    /// Leaves the surface and the line around the field to what holds it.
    pub fn bare(mut self) -> Self {
        self.is_bare = true;
        self
    }

    /// Has `escape` leave a search field at once, with its text.
    pub fn keeps_text(mut self) -> Self {
        self.keeps_text = true;
        self
    }

    /// Shows the parts of the text that `find` gives as chips. They stay text to the user.
    pub fn chips(mut self, find: FindChips, cx: &mut Context<Self>) -> Self {
        self.chips = Some(Chips {
            find,
            layer: self
                .editor
                .update(cx, |editor, _| editor.add_decoration_layer(0)),
            _theme_changes: observe_theme(cx, |this, cx| this.show_chips(cx)),
        });
        self
    }

    fn show_chips(&self, cx: &mut Context<Self>) {
        let Some(chips) = &self.chips else {
            return;
        };
        let colors = &cx.theme().colors;
        let mut style = MarkStyle {
            corner_radius: CHIP_RADIUS,
            outset: CHIP_OUTSET,
            ..MarkStyle::default()
        };
        style.text.background_color = Some(colors.accent_subtle);
        style.text.color = Some(colors.accent_text);
        let style = Arc::new(style);
        let text = self.editor.read(cx).buffer().read(cx).snapshot();
        let found = (chips.find)(&text.to_string());
        let marks = found
            .into_iter()
            .map(|range| Decoration::mark(range, style.clone()));
        match DecorationSet::new(&text, marks) {
            Ok(marks) => self.editor.update(cx, |editor, cx| {
                editor.set_decorations(chips.layer, marks, cx);
            }),
            Err(error) => log::error!("the chips of a field cannot show: {error}"),
        }
    }

    pub fn text(&self, cx: &App) -> String {
        self.editor.read(cx).snapshot().to_string()
    }

    /// Replaces the text and puts the caret after it. The user can undo it.
    pub fn set_text(&mut self, text: &str, cx: &mut Context<Self>) {
        if self.text(cx) == text {
            return;
        }
        self.editor.update(cx, |editor, cx| {
            editor.select_all(cx);
            editor.insert(text, editor::EditKind::Other, cx);
        });
    }

    /// Selects a range of bytes, such as a file's name without its extension. It stays selected
    /// when the field gets the focus next.
    pub fn select(&mut self, range: Range<usize>, cx: &mut Context<Self>) {
        self.editor.update(cx, |editor, cx| {
            editor.set_selections(Selection::new(range.start, range.end), cx);
        });
    }

    pub fn set_disabled(&mut self, is_disabled: bool, cx: &mut Context<Self>) {
        self.is_disabled = is_disabled;
        cx.notify();
    }

    fn is_empty(&self, cx: &App) -> bool {
        self.editor.read(cx).snapshot().is_empty()
    }

    fn submit(&mut self, _: &InsertNewline, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(TextFieldEvent::Submitted);
    }

    fn cancel(&mut self, _: &KeepPrimarySelection, _: &mut Window, cx: &mut Context<Self>) {
        if self.kind == Kind::Search && !self.keeps_text && !self.is_empty(cx) {
            self.set_text("", cx);
            return;
        }
        cx.emit(TextFieldEvent::Cancelled);
        cx.propagate();
    }

    fn clear_button(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        div()
            .id("clear")
            .role(Role::Button)
            .aria_label(tr!("Clear"))
            .flex_none()
            .cursor_default()
            .text_color(cx.theme().colors.text_muted)
            .child(Icon::new(IconName::CircleCloseFilled).size(IconSize::Small))
            .on_click(cx.listener(|this, _, window, cx| {
                this.set_text("", cx);
                window.focus(&this.focus_handle(cx), cx);
            }))
    }
}

fn editor_style(kind: Kind, theme: &ActiveTheme, color: Hsla) -> EditorStyle {
    let font = &theme.fonts.ui;
    EditorStyle {
        text: TextStyle {
            color,
            font_family: font.family.clone(),
            font_fallbacks: Some(font.fallbacks.clone()),
            font_size: kind.font_size(theme).into(),
            line_height: kind.line_height().into(),
            ..TextStyle::default()
        },
        caret: theme.colors.caret,
        caret_width: CARET_WIDTH,
        selection: theme.colors.selection,
        padding: Edges::default(),
        ..EditorStyle::default()
    }
}

impl EventEmitter<TextFieldEvent> for TextField {}

impl Focusable for TextField {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.editor.focus_handle(cx)
    }
}

impl Render for TextField {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let styles = cx.styles();
        let theme = cx.theme().clone();
        let colors = &theme.colors;
        let kind = self.kind;
        let color = match kind {
            Kind::Text | Kind::Search => styles.text_field.text,
            Kind::Command => colors.text,
        };
        let style = editor_style(kind, &theme, color);
        if *self.editor.read(cx).style() != style {
            self.editor
                .update(cx, |editor, cx| editor.set_style(style, cx));
        }
        let focus = self.focus_handle(cx);
        let is_focused = focus.is_focused(window);
        let is_empty = self.is_empty(cx);
        let height = self.size.height(&theme);
        let (role, padding) = match self.kind {
            Kind::Text if self.is_bare => (Role::TextInput, rems_from_px(0.0)),
            Kind::Text => (Role::TextInput, FIELD_PADDING),
            Kind::Search => (Role::SearchInput, rems_from_px(9.0)),
            Kind::Command => (Role::SearchInput, rems_from_px(0.0)),
        };
        let line = |text: SharedString, color| {
            div()
                .absolute()
                .inset_0()
                .truncate()
                .line_height(kind.line_height())
                .text_size(kind.font_size(&theme))
                .text_color(color)
                .child(text)
        };
        let still_text = if is_empty {
            Some(line(self.placeholder.clone(), colors.text_placeholder))
        } else if self.is_disabled {
            Some(line(self.text(cx).into(), colors.text_disabled))
        } else {
            None
        };
        let field = div().id("text-field");
        let field = match kind {
            Kind::Command => field,
            Kind::Text | Kind::Search if self.is_bare => field,
            Kind::Text | Kind::Search => styles.text_field.apply(field, is_focused, &theme),
        };
        let icon_size = match kind {
            Kind::Command => rems_from_px(20.0),
            Kind::Text | Kind::Search => IconSize::Small.rems(),
        };
        field
            .role(role)
            .aria_label(self.label.clone())
            .aria_value(self.text(cx))
            .when(!self.placeholder.is_empty(), |field| {
                field.aria_placeholder(self.placeholder.clone())
            })
            .when(!self.is_disabled, |field| {
                field
                    .cursor_text()
                    // The editor inside is the tab stop, with the same handle.
                    .track_focus(&focus.tab_stop(false))
                    .on_a11y_action(Action::SetValue, {
                        let field = cx.weak_entity();
                        move |data, _, cx| {
                            let Some(ActionData::Value(value)) = data else {
                                return;
                            };
                            if let Some(field) = field.upgrade() {
                                field.update(cx, |field, cx| field.set_text(value, cx));
                            }
                        }
                    })
            })
            .on_action(cx.listener(Self::submit))
            .on_action(cx.listener(Self::cancel))
            .flex()
            .items_center()
            .gap(rems_from_px(if kind == Kind::Command { 12.0 } else { 6.0 }))
            .w_full()
            .h(height)
            .px(padding)
            .when(kind != Kind::Text, |field| {
                field.child(
                    Icon::new(IconName::Search)
                        .size(icon_size)
                        .color(colors.text_muted),
                )
            })
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .h(kind.line_height())
                    .children(still_text)
                    .when(!self.is_disabled, |line| line.child(self.editor.clone())),
            )
            .when(
                self.kind == Kind::Search && !is_empty && !self.is_disabled,
                |field| field.child(self.clear_button(cx)),
            )
    }
}
