use std::rc::Rc;

use gpui::{
    App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable, InteractiveElement,
    IntoElement, ParentElement, Render, SharedString, Styled, Subscription, Task, WeakEntity,
    Window, div, prelude::FluentBuilder,
};
use language::tr;
use markdown_ui::{
    Accept, MessageField, MessageFieldEvent, Suggestion, SuggestionSource, Suggestions, Typed,
};
use ui::{
    Button, ButtonVariant, ControlSize, IconName, Label, LabelSize, ThemeContext, Tone,
    rems_from_px,
};

use crate::NoteComments;

const MOST_PEOPLE: usize = 6;

/// A field for the text of a comment. `enter` sends it.
pub struct Composer {
    label: SharedString,
    submit_label: SharedString,
    field: Entity<MessageField>,
    problem: Option<SharedString>,
    is_busy: bool,
    _people: Rc<dyn SuggestionSource>,
    _subscriptions: [Subscription; 2],
}

pub enum ComposerEvent {
    Submitted(String),
    Cancelled,
}

impl EventEmitter<ComposerEvent> for Composer {}

impl Composer {
    pub(crate) fn new(
        note: &Entity<NoteComments>,
        text: &str,
        label: impl Into<SharedString>,
        placeholder: impl Into<SharedString>,
        submit_label: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let label = label.into();
        let field = cx.new(|cx| MessageField::new(label.clone(), placeholder, text, window, cx));
        let people: Rc<dyn SuggestionSource> = Rc::new(People {
            note: note.downgrade(),
        });
        field.update(cx, |field, cx| field.add_suggestions(&people, cx));
        Self {
            label,
            submit_label: submit_label.into(),
            _subscriptions: [
                cx.observe(&field, |_, _, cx| cx.notify()),
                cx.subscribe(&field, |this, _, event, cx| match event {
                    MessageFieldEvent::Submitted => this.submit(cx),
                    MessageFieldEvent::Cancelled => cx.emit(ComposerEvent::Cancelled),
                }),
            ],
            field,
            problem: None,
            is_busy: false,
            _people: people,
        }
    }

    pub fn text(&self, cx: &App) -> String {
        self.field.read(cx).text(cx)
    }

    /// Shows why the text was not sent. The text stays.
    pub(crate) fn fail(&mut self, problem: SharedString, cx: &mut Context<Self>) {
        self.problem = Some(problem);
        self.is_busy = false;
        cx.notify();
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        let text = self.text(cx);
        if !self.is_busy && !text.trim().is_empty() {
            self.is_busy = true;
            self.problem = None;
            cx.emit(ComposerEvent::Submitted(text));
            cx.notify();
        }
    }
}

impl Focusable for Composer {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.field.focus_handle(cx)
    }
}

impl Render for Composer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let is_focused = self.focus_handle(cx).is_focused(window);
        let is_empty = self.field.read(cx).is_empty(cx);
        let field = div()
            .debug_selector(|| "comment-field".to_owned())
            .w_full()
            .px(rems_from_px(10.))
            .py(rems_from_px(5.))
            .rounded(theme.metrics.radius)
            .bg(theme.colors.input)
            .border_1()
            .border_color(if is_focused {
                theme.colors.border_focus
            } else {
                theme.colors.input_border
            })
            .child(self.field.clone());
        let submit = Button::new("comment-submit", self.submit_label.clone())
            .size(ControlSize::Small)
            .disabled(is_empty || self.is_busy)
            .on_click(cx.listener(|this, _, _, cx| this.submit(cx)));
        let cancel = Button::new("comment-cancel", tr!("Cancel"))
            .size(ControlSize::Small)
            .variant(ButtonVariant::Ghost)
            .on_click(cx.listener(|_, _, _, cx| cx.emit(ComposerEvent::Cancelled)));
        div()
            .id(self.label.clone())
            .flex()
            .flex_col()
            .gap(rems_from_px(6.))
            .child(field)
            .when_some(self.problem.clone(), |composer, problem| {
                let problem = Label::new(problem).size(LabelSize::Small).tone(Tone::Error);
                composer.child(problem)
            })
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(rems_from_px(6.))
                    .child(cancel)
                    .child(
                        div()
                            .debug_selector(|| "comment-submit".to_owned())
                            .child(submit),
                    ),
            )
    }
}

/// The members of the vault, after `@`.
struct People {
    note: WeakEntity<NoteComments>,
}

impl SuggestionSource for People {
    fn suggest(&self, typed: &Typed, cx: &mut App) -> Task<Option<Suggestions>> {
        let is_part = |part: char| !part.is_whitespace() && !matches!(part, '@' | '[' | ']');
        let (Some(range), Some(note)) = (typed.word('@', is_part), self.note.upgrade()) else {
            return Task::ready(None);
        };
        let query = typed
            .text()
            .slice(range.start + 1..range.end)
            .to_lowercase();
        let mut people: Vec<_> = note.read(cx).people(cx);
        people.retain(|(name, _)| name.to_lowercase().contains(&query));
        people.sort_by_key(|(name, _)| !name.to_lowercase().starts_with(&query));
        let items = people.into_iter().take(MOST_PEOPLE).map(|(name, _)| {
            let accept = Accept::Insert(format!("@{name} "));
            Suggestion {
                icon: Some(IconName::Mention.into()),
                ..Suggestion::new(name, accept)
            }
        });
        let items: Vec<_> = items.collect();
        Task::ready((!items.is_empty()).then_some(Suggestions {
            range,
            items,
            selects_first: true,
        }))
    }
}
