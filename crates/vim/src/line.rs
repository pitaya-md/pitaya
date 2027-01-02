//! The line at the bottom where `:`, `/` and `?` are typed.

use gpui::{
    AnyElement, App, AppContext, Context, Entity, Focusable, InteractiveElement, IntoElement,
    ParentElement, Pixels, Render, SharedString, StatefulInteractiveElement, Styled, Subscription,
    Window, div, prelude::FluentBuilder, px,
};
use language::tr;
use ui::{TextField, TextFieldEvent, ThemeContext};

use crate::{
    Vim,
    command::{Key, Motion, Target, Verb},
    ex::{ExCommand, ExCommands, is_own, name_in},
    macros::{Recording, Step},
    registers::{Search, shared},
};

const MAX_CHOICES: usize = 5;
const PADDING: Pixels = px(8.);

pub(crate) enum CommandLine {
    Typing {
        prompt: char,
        field: Entity<TextField>,
        /// The command of the app that Tab completes.
        chosen: usize,
        _subscription: Subscription,
    },
    /// Why something could not be done, until the next key.
    Message(SharedString),
}

impl CommandLine {
    pub fn is_message(&self) -> bool {
        matches!(self, Self::Message(_))
    }

    pub fn is_focused(&self, window: &Window, cx: &App) -> bool {
        match self {
            Self::Typing { field, .. } => field.focus_handle(cx).is_focused(window),
            Self::Message(_) => false,
        }
    }
}

impl Vim {
    pub(crate) fn open_line(
        &mut self,
        prompt: char,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let label = if prompt == ':' {
            tr!("Command")
        } else {
            tr!("Search")
        };
        let field = cx.new(|cx| {
            let mut field = TextField::new(label, window, cx);
            field.set_text(text, cx);
            field.select(text.len()..text.len(), cx);
            field
        });
        let subscription =
            cx.subscribe_in(&field, window, |this, _, event, window, cx| match event {
                TextFieldEvent::Changed => this.search_as_typed(cx),
                TextFieldEvent::Submitted => this.submit_line(window, cx),
                TextFieldEvent::Cancelled => this.cancel_line(window, cx),
                TextFieldEvent::Blurred => {
                    this.record(Step::Key(Key::Escape));
                    this.line = None;
                    this.waiting = None;
                    cx.notify();
                }
            });
        window.focus(&field.focus_handle(cx), cx);
        self.line = Some(CommandLine::Typing {
            prompt,
            field,
            chosen: 0,
            _subscription: subscription,
        });
        cx.notify();
    }

    pub(crate) fn show_message(
        &mut self,
        message: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) {
        self.line = Some(CommandLine::Message(message.into()));
        cx.notify();
    }

    pub(crate) fn close_line(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(CommandLine::Typing { .. }) = self.line.take() {
            window.focus(&self.editor.focus_handle(cx), cx);
        }
        cx.notify();
    }

    fn cancel_line(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.record(Step::Key(Key::Escape));
        if let Some((prompt, _)) = self.typed(cx)
            && prompt != ':'
        {
            let snapshot = self.snapshot(cx);
            self.mark_found(&snapshot, Vec::new(), cx);
            let head = self.head(cx);
            self.editor
                .update(cx, |editor, cx| editor.scroll_to_offset(head, cx));
        }
        self.waiting = None;
        self.close_line(window, cx);
    }

    fn typed(&self, cx: &App) -> Option<(char, String)> {
        match &self.line {
            Some(CommandLine::Typing { prompt, field, .. }) => {
                Some((*prompt, field.read(cx).text(cx)))
            }
            _ => None,
        }
    }

    /// Shows where a search leads before it is submitted.
    fn search_as_typed(&mut self, cx: &mut Context<Self>) {
        if let Some(CommandLine::Typing { chosen, .. }) = &mut self.line {
            *chosen = 0;
        }
        cx.notify();
        let Some((prompt, pattern)) = self.typed(cx).filter(|(prompt, _)| *prompt != ':') else {
            return;
        };
        let search = Search::typed(&pattern, prompt == '/');
        let matches = self.find(&search, cx);
        let head = self.head(cx);
        let next = if search.is_forward {
            let next = matches.iter().find(|found| found.start > head);
            next.or(matches.first())
        } else {
            let before = matches.iter().rfind(|found| found.start < head);
            before.or(matches.last())
        };
        let shown = next.map_or(head, |found| found.start);
        self.editor
            .update(cx, |editor, cx| editor.scroll_to_offset(shown, cx));
    }

    fn submit_line(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((prompt, typed)) = self.typed(cx) else {
            return;
        };
        if prompt == ':' {
            let name = name_in(&typed);
            let choices = choices(name, cx);
            let is_complete = is_own(name, cx) || choices.iter().any(|choice| choice.name == name);
            if !is_complete && !choices.is_empty() {
                return self.complete(cx);
            }
        }
        let waiting = self.waiting.take();
        self.close_line(window, cx);
        self.waiting = waiting;
        self.record(Step::Line(typed.clone()));
        self.submit(prompt, &typed, window, cx);
    }

    /// Does what a line after `:`, `/` or `?` says.
    pub(crate) fn submit(
        &mut self,
        prompt: char,
        typed: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if prompt == ':' {
            shared(cx).last_line = Some(typed.to_owned());
            return self.run_line(typed, window, cx);
        }
        let waiting = self.waiting.take();
        let is_forward = prompt == '/';
        if !typed.is_empty() {
            shared(cx).search = Some(Search::typed(typed, is_forward));
        } else if let Some(search) = &mut shared(cx).search {
            search.is_forward = is_forward;
        }
        let Some(mut command) = waiting else {
            return;
        };
        let motion = Motion::RepeatSearch { is_reversed: false };
        command.verb = match command.verb {
            Verb::Operate(operator, _) => Verb::Operate(operator, Target::Motion(motion)),
            _ => Verb::Move(motion),
        };
        self.run(command, window, cx);
    }

    /// Whether the line took a key that its field would not understand.
    pub(crate) fn press_in_line(
        &mut self,
        key: Key,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((prompt, typed)) = self.typed(cx) else {
            return false;
        };
        match key {
            Key::Escape => self.cancel_line(window, cx),
            Key::Backspace if typed.is_empty() => self.cancel_line(window, cx),
            Key::Up | Key::Down if prompt == ':' => {
                let count = choices(name_in(&typed), cx).len();
                if let Some(CommandLine::Typing { chosen, .. }) = &mut self.line
                    && count > 0
                {
                    let step = if key == Key::Down { 1 } else { count - 1 };
                    *chosen = (*chosen + step) % count;
                }
                cx.notify();
            }
            Key::Tab if prompt == ':' => self.complete(cx),
            Key::Tab => {}
            _ => return false,
        }
        true
    }

    fn complete(&mut self, cx: &mut Context<Self>) {
        let Some(CommandLine::Typing { field, chosen, .. }) = &self.line else {
            return;
        };
        let typed = field.read(cx).text(cx);
        let name = name_in(&typed);
        if let Some(choice) = choices(name, cx).get(*chosen) {
            let start = typed.len() - typed.trim_start_matches(|c: char| !c.is_alphabetic()).len();
            let rest = &typed[start + name.len()..];
            let completed = format!("{}{}{rest}", &typed[..start], choice.name);
            field.update(cx, |field, cx| field.set_text(&completed, cx));
        }
    }

    fn choice(
        &self,
        index: usize,
        choice: ExCommand,
        chosen: usize,
        cx: &Context<Self>,
    ) -> AnyElement {
        let colors = &cx.theme().colors;
        div()
            .id(index)
            .flex()
            .gap_2()
            .px(PADDING)
            .py_0p5()
            .when(index == chosen, |row| row.bg(colors.fill_quiet))
            .child(choice.name)
            .child(div().text_color(colors.text_muted).child(choice.label))
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(CommandLine::Typing { chosen, .. }) = &mut this.line {
                    *chosen = index;
                }
                this.complete(cx);
            }))
            .into_any_element()
    }
}

/// The commands of the app that a name could mean, the ones that start with it first.
fn choices(name: &str, cx: &App) -> Vec<ExCommand> {
    let name = name.to_lowercase();
    let mut choices = ExCommands::all(cx);
    choices.retain(|choice| {
        choice.name.starts_with(&name) || choice.label.to_lowercase().contains(&name)
    });
    choices.sort_by_key(|choice| !choice.name.starts_with(&name));
    choices.truncate(MAX_CHOICES);
    choices
}

impl Render for Vim {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let bar = div()
            .flex_none()
            .w_full()
            .border_t_1()
            .border_color(theme.colors.border_subtle)
            .text_size(theme.metrics.font_size)
            .text_color(theme.colors.text);
        match &self.line {
            None => match &self.recording {
                Some(Recording { register, .. }) => bar
                    .p(PADDING)
                    .text_color(theme.colors.text_muted)
                    .child(tr!("Recording @{register}")),
                None => div(),
            },
            Some(CommandLine::Message(message)) => bar
                .p(PADDING)
                .text_color(theme.colors.text_muted)
                .child(message.clone()),
            Some(CommandLine::Typing {
                prompt,
                field,
                chosen,
                ..
            }) => {
                let found = match prompt {
                    ':' => choices(name_in(&field.read(cx).text(cx)), cx),
                    _ => Vec::new(),
                };
                let rows = found.into_iter().enumerate();
                let rows = rows.map(|(index, choice)| self.choice(index, choice, *chosen, cx));
                let rows: Vec<_> = rows.collect();
                bar.children(rows).child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .p(PADDING)
                        .child(prompt.to_string())
                        .child(div().flex_1().child(field.clone())),
                )
            }
        }
    }
}
