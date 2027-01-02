use std::ops::Range;

use editor::actions::{
    Backspace, Copy, Cut, Delete, DeleteToPreviousWordStart, DeleteToRowStart, InsertNewline,
    KeepPrimarySelection, MoveLeft, MoveRight, MoveToRowEnd, MoveToRowLeft, MoveToRowRight,
    MoveToRowStart, Paste, SINGLE_LINE_KEY_CONTEXT, SelectAll, SelectLeft, SelectRight,
};
use gpui::{
    Bounds, Context, ElementInputHandler, EntityInputHandler, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, MouseButton, MouseDownEvent, ParentElement, Pixels, Point,
    Render, Role, StatefulInteractiveElement, Styled, Subscription, UTF16Selection, Window, canvas,
    div, point, prelude::FluentBuilder, px, size,
};
use language::Name;
use native_ui::SecureInput;
use zeroize::Zeroizing;

use crate::{TextFieldEvent, ThemeContext, active_theme::StylesContext, text_field::FIELD_PADDING};

const LINE_HEIGHT: Pixels = px(16.0);
const DOT: Pixels = px(6.0);
/// From the start of one dot to the start of the next.
const STEP: f32 = 9.0;
const CARET_WIDTH: Pixels = px(2.0);

/// One line of text that shows as dots.
///
/// The text cannot be copied, spoken or undone, and it leaves memory when it changes. That is why
/// this is not a [`TextField`](crate::TextField) that hides its text.
pub struct PasswordField {
    label: Name,
    placeholder: Name,
    text: Zeroizing<String>,
    /// In characters, where the selection started and where the caret is.
    anchor: usize,
    caret: usize,
    /// What an input method is composing, such as an accent before its letter.
    marked: Option<Range<usize>>,
    is_disabled: bool,
    focus: FocusHandle,
    bounds: Bounds<Pixels>,
    secure_input: Option<SecureInput>,
    _subscriptions: [Subscription; 4],
}

impl EventEmitter<TextFieldEvent> for PasswordField {}

impl Focusable for PasswordField {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

impl PasswordField {
    /// `label` names the field to assistive technology.
    pub fn new(label: impl Into<Name>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        let subscriptions = [
            cx.on_focus(&focus, window, |this, window, cx| {
                this.follow_focus(window);
                cx.notify();
            }),
            cx.observe_window_activation(window, |this, window, _| this.follow_focus(window)),
            cx.on_app_quit(|this, _| {
                this.secure_input = None;
                async {}
            }),
            cx.on_blur(&focus, window, |this, window, cx| {
                this.follow_focus(window);
                this.marked = None;
                cx.emit(TextFieldEvent::Blurred);
                cx.notify();
            }),
        ];
        Self {
            label: label.into(),
            placeholder: Name::default(),
            text: Zeroizing::default(),
            anchor: 0,
            caret: 0,
            marked: None,
            is_disabled: false,
            focus,
            bounds: Bounds::default(),
            secure_input: None,
            _subscriptions: subscriptions,
        }
    }

    /// What the field shows while it is empty.
    pub fn placeholder(mut self, placeholder: impl Into<Name>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    pub fn text(&self) -> Zeroizing<String> {
        self.text.clone()
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    pub fn set_text(&mut self, text: &str, cx: &mut Context<Self>) {
        self.replace(0..self.len(), text, cx);
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.set_text("", cx);
    }

    pub fn set_disabled(&mut self, is_disabled: bool, cx: &mut Context<Self>) {
        self.is_disabled = is_disabled;
        cx.notify();
    }

    /// Whether other programs are kept from reading the keyboard.
    pub fn has_secure_input(&self) -> bool {
        self.secure_input.is_some()
    }

    fn follow_focus(&mut self, window: &Window) {
        let is_typed_in = self.focus.is_focused(window) && window.is_window_active();
        if is_typed_in != self.has_secure_input() {
            self.secure_input = is_typed_in.then(|| SecureInput::start(window));
        }
    }

    fn len(&self) -> usize {
        self.text.chars().count()
    }

    fn selection(&self) -> Range<usize> {
        self.anchor.min(self.caret)..self.anchor.max(self.caret)
    }

    fn byte(&self, character: usize) -> usize {
        let mut starts = self.text.char_indices().map(|(start, _)| start);
        starts.nth(character).unwrap_or(self.text.len())
    }

    /// Builds the new text apart, so that the old one is cleared as a whole.
    fn replace(&mut self, range: Range<usize>, text: &str, cx: &mut Context<Self>) {
        let bytes = self.byte(range.start)..self.byte(range.end);
        let mut new = Zeroizing::new(String::with_capacity(self.text.len() + text.len()));
        new.push_str(&self.text[..bytes.start]);
        new.push_str(text);
        new.push_str(&self.text[bytes.end..]);
        let has_changed = *new != *self.text;
        self.text = new;
        self.place(range.start + text.chars().count(), false, cx);
        if has_changed {
            cx.emit(TextFieldEvent::Changed);
        }
    }

    fn place(&mut self, caret: usize, is_selecting: bool, cx: &mut Context<Self>) {
        self.caret = caret.min(self.len());
        if !is_selecting {
            self.anchor = self.caret;
        }
        cx.notify();
    }

    fn delete(&mut self, range: Range<usize>, cx: &mut Context<Self>) {
        let selection = self.selection();
        let range = if selection.is_empty() {
            range
        } else {
            selection
        };
        self.marked = None;
        self.replace(range, "", cx);
    }

    fn select_all(&mut self, cx: &mut Context<Self>) {
        self.anchor = 0;
        self.place(self.len(), true, cx);
    }

    fn move_by_one(&mut self, is_forward: bool, cx: &mut Context<Self>) {
        let selection = self.selection();
        let caret = match (selection.is_empty(), is_forward) {
            (true, true) => self.caret + 1,
            (true, false) => self.caret.saturating_sub(1),
            (false, true) => selection.end,
            (false, false) => selection.start,
        };
        self.place(caret, false, cx);
    }

    fn paste(&mut self, _: &Paste, _: &mut Window, cx: &mut Context<Self>) {
        let pasted = cx.read_from_clipboard().and_then(|item| item.text());
        let Some(pasted) = pasted.map(Zeroizing::new) else {
            return;
        };
        self.replace(self.selection(), pasted.trim_end_matches(['\r', '\n']), cx);
    }

    /// How far the dots move to the left so that the caret shows.
    fn shift(&self) -> f32 {
        let width = f32::from(self.bounds.size.width - CARET_WIDTH);
        (self.caret as f32 * STEP - width).max(0.0)
    }

    fn character_at(&self, position: Point<Pixels>) -> usize {
        let distance = f32::from(position.x - self.bounds.left()) + self.shift();
        ((distance / STEP).round().max(0.0) as usize).min(self.len())
    }

    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_disabled {
            return;
        }
        window.focus(&self.focus, cx);
        if event.click_count > 1 {
            self.select_all(cx);
        } else {
            let character = self.character_at(event.position);
            self.place(character, event.modifiers.shift, cx);
        }
    }

    fn utf16_of(&self, character: usize) -> usize {
        self.text.chars().take(character).map(char::len_utf16).sum()
    }

    fn character_of(&self, offset: usize) -> usize {
        let mut passed = 0;
        let characters = self.text.chars().take_while(|character| {
            passed += character.len_utf16();
            passed <= offset
        });
        characters.count()
    }

    fn input_target(&self, range: Option<Range<usize>>) -> Range<usize> {
        range
            .map(|range| self.character_of(range.start)..self.character_of(range.end))
            .or_else(|| self.marked.clone())
            .unwrap_or_else(|| self.selection())
    }
}

impl EntityInputHandler for PasswordField {
    fn text_for_range(
        &mut self,
        _: Range<usize>,
        _: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        None
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let selection = self.selection();
        Some(UTF16Selection {
            range: self.utf16_of(selection.start)..self.utf16_of(selection.end),
            reversed: self.caret < self.anchor,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        let marked = self.marked.as_ref()?;
        Some(self.utf16_of(marked.start)..self.utf16_of(marked.end))
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target = self.input_target(range);
        self.marked = None;
        self.replace(target, text, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target = self.input_target(range);
        let marked = target.start..target.start + text.chars().count();
        self.replace(target, text, cx);
        self.marked = (!marked.is_empty()).then_some(marked);
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let start = self.character_of(range.start) as f32 * STEP - self.shift();
        let origin = bounds.origin + point(px(start), Pixels::ZERO);
        Some(Bounds::new(origin, size(CARET_WIDTH, bounds.size.height)))
    }

    fn character_index_for_point(
        &mut self,
        position: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        Some(self.utf16_of(self.character_at(position)))
    }

    fn accepts_text_input(&self, _: &mut Window, _: &mut Context<Self>) -> bool {
        !self.is_disabled
    }
}

impl Render for PasswordField {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let colors = &theme.colors;
        let height = theme.metrics.control_height;
        let is_focused = self.focus.is_focused(window) && !self.is_disabled;
        let at = |character: usize| px(character as f32 * STEP - self.shift());
        let selection = self.selection();
        let color = if self.is_disabled {
            colors.text_disabled
        } else {
            cx.styles().text_field.text
        };
        let dots = (0..self.len()).map(|index| {
            div()
                .absolute()
                .top((LINE_HEIGHT - DOT) / 2.0)
                .left(at(index) + px((STEP - f32::from(DOT)) / 2.0))
                .size(DOT)
                .rounded_full()
                .bg(color)
        });
        let input = canvas(|_, _, _| {}, {
            let (field, focus) = (cx.entity(), self.focus.clone());
            move |bounds, (), window, cx| {
                field.update(cx, |field, cx| {
                    if field.bounds != bounds {
                        field.bounds = bounds;
                        cx.notify();
                    }
                });
                window.handle_input(&focus, ElementInputHandler::new(bounds, field), cx);
            }
        });
        let field = div().id("password-field");
        cx.styles()
            .text_field
            .apply(field, is_focused, &theme)
            .role(Role::PasswordInput)
            .aria_label(self.label.text())
            .when(!self.placeholder.text().is_empty(), |field| {
                field.aria_placeholder(self.placeholder.text())
            })
            .key_context(SINGLE_LINE_KEY_CONTEXT)
            .when(!self.is_disabled, |field| {
                field
                    .cursor_text()
                    .track_focus(&self.focus.clone().tab_stop(true))
            })
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .on_action(cx.listener(|this, _: &MoveLeft, _, cx| this.move_by_one(false, cx)))
            .on_action(cx.listener(|this, _: &MoveRight, _, cx| this.move_by_one(true, cx)))
            .on_action(cx.listener(|this, _: &MoveToRowStart, _, cx| this.place(0, false, cx)))
            .on_action(cx.listener(|this, _: &MoveToRowLeft, _, cx| this.place(0, false, cx)))
            .on_action(cx.listener(|this, _: &MoveToRowEnd, _, cx| {
                this.place(usize::MAX, false, cx);
            }))
            .on_action(cx.listener(|this, _: &MoveToRowRight, _, cx| {
                this.place(usize::MAX, false, cx);
            }))
            .on_action(cx.listener(|this, _: &SelectLeft, _, cx| {
                this.place(this.caret.saturating_sub(1), true, cx);
            }))
            .on_action(cx.listener(|this, _: &SelectRight, _, cx| {
                this.place(this.caret + 1, true, cx);
            }))
            .on_action(cx.listener(|this, _: &SelectAll, _, cx| this.select_all(cx)))
            .on_action(cx.listener(|this, _: &Backspace, _, cx| {
                this.delete(this.caret.saturating_sub(1)..this.caret, cx);
            }))
            .on_action(cx.listener(|this, _: &Delete, _, cx| {
                this.delete(this.caret..(this.caret + 1).min(this.len()), cx);
            }))
            .on_action(cx.listener(|this, _: &DeleteToRowStart, _, cx| {
                this.delete(0..this.caret, cx);
            }))
            .on_action(cx.listener(|this, _: &DeleteToPreviousWordStart, _, cx| {
                this.delete(0..this.caret, cx);
            }))
            .on_action(cx.listener(Self::paste))
            .on_action(|_: &Copy, _, _| {})
            .on_action(|_: &Cut, _, _| {})
            .on_action(cx.listener(|_, _: &InsertNewline, _, cx| {
                cx.emit(TextFieldEvent::Submitted);
            }))
            .on_action(cx.listener(|_, _: &KeepPrimarySelection, _, cx| {
                cx.emit(TextFieldEvent::Cancelled);
                cx.propagate();
            }))
            .flex()
            .items_center()
            .w_full()
            .h(height)
            .px(FIELD_PADDING)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .h(LINE_HEIGHT)
                    .overflow_hidden()
                    .when(is_focused && !selection.is_empty(), |line| {
                        line.child(
                            div()
                                .absolute()
                                .top_0()
                                .left(at(selection.start))
                                .w(at(selection.end) - at(selection.start))
                                .h_full()
                                .bg(colors.selection),
                        )
                    })
                    .children(dots)
                    .when(
                        self.is_empty() && !self.placeholder.text().is_empty(),
                        |line| {
                            line.child(
                                div()
                                    .truncate()
                                    .line_height(LINE_HEIGHT)
                                    .text_size(theme.metrics.font_size)
                                    .text_color(colors.text_placeholder)
                                    .child(self.placeholder.text()),
                            )
                        },
                    )
                    .when(is_focused && selection.is_empty(), |line| {
                        line.child(
                            div()
                                .absolute()
                                .top_0()
                                .left(at(self.caret))
                                .w(CARET_WIDTH)
                                .h_full()
                                .bg(colors.caret),
                        )
                    })
                    .child(input.absolute().inset_0()),
            )
    }
}
