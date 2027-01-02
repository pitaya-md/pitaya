use std::rc::Rc;

use gpui::{
    App, AppContext, Context, DismissEvent, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, ParentElement, Render, Styled, Subscription, Window, div, px,
};
use indexmap::IndexMap;
use jiff::Zoned;
use language::{Text, tr};
use templates::{
    Context as Values, CustomValue, RenderError, Template, Transform, ValueSource,
    is_custom_value_name, render_value,
};
use ui::{
    Button, ButtonVariant, Checkbox, Label, LabelSize, PopUpButton, TextField, TextFieldEvent,
    Tone, rems_from_px,
};

const WIDTH: f32 = 420.;
const DATE_FORMATS: [&str; 5] = ["yyyy-MM-dd", "dd/MM/yyyy", "MM/dd/yyyy", "yyyy-Www", "yyyy"];
const TIME_FORMATS: [&str; 2] = ["HH:mm", "HH:mm:ss"];
const SOURCES: [Text; 5] = [
    tr!("Today’s Date"),
    tr!("Current Time"),
    tr!("Note Name"),
    tr!("Folder"),
    tr!("Vault Name"),
];
const HINT: Text = tr!(
    "Values like note.title or now, and filters like date(\"yyyy\"), slug, upper or \
     default(\"text\")."
);

/// The values that only one template has: the expression of each name.
pub(crate) type CustomValues = IndexMap<String, String>;

type OnSave = Rc<dyn Fn(String, String, &mut Window, &mut App)>;

/// What the examples in the dialog are made with.
pub(crate) struct Example {
    pub template: Template,
    pub vault_name: String,
}

impl Example {
    pub fn render(&self, expression: &str, custom: &CustomValues) -> Result<String, RenderError> {
        let now = Zoned::now();
        let values = Values {
            now: &now,
            vault_name: &self.vault_name,
            vault_path: "",
            template_name: &self.template.name,
            note_title: tr!("New note").as_str(),
            note_file_name: tr!("New note.md").as_str(),
            note_folder: &self.template.target_folder_pattern,
            custom: Some(custom),
        };
        render_value(expression, &values)
    }
}

/// Asks for a value of a template: its name, and what it stands for.
pub(crate) struct CustomValueDialog {
    is_new: bool,
    /// The other values of the template.
    others: CustomValues,
    example: Example,
    source: ValueSource,
    is_written: bool,
    name: Entity<TextField>,
    fallback: Entity<TextField>,
    expression: Entity<TextField>,
    on_save: OnSave,
    _subscriptions: [Subscription; 3],
}

impl CustomValueDialog {
    /// `current` is the name of the value to change, or nothing for a new one.
    pub fn new(
        current: Option<&str>,
        mut values: CustomValues,
        example: Example,
        on_save: impl Fn(String, String, &mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let written = current.and_then(|name| values.shift_remove(name));
        let read = written.as_deref().map(CustomValue::parse);
        let is_written = matches!(read, Some(None));
        let value = read.flatten().unwrap_or(CustomValue {
            source: ValueSource::Date {
                format: "dd/MM/yyyy".to_owned(),
            },
            fallback: String::new(),
        });
        let written = written.unwrap_or_else(|| value.expression());
        let mut field = |label: &'static str, placeholder: &'static str, text: &str| {
            let field = cx.new(|cx| TextField::new(label, window, cx).placeholder(placeholder));
            field.update(cx, |field, cx| field.set_text(text, cx));
            field
        };
        let name = field(tr!("Name").as_str(), "dueDate", current.unwrap_or_default());
        let fallback = field(
            tr!("If it is empty, use").as_str(),
            tr!("Nothing").as_str(),
            &value.fallback,
        );
        let expression = field(tr!("Expression").as_str(), "note.title | slug", &written);
        let subscriptions = [&name, &fallback, &expression].map(|field| {
            cx.subscribe_in(field, window, |this, _, event, window, cx| match event {
                TextFieldEvent::Submitted => this.submit(window, cx),
                TextFieldEvent::Changed => cx.notify(),
                TextFieldEvent::Cancelled | TextFieldEvent::Blurred => {}
            })
        });
        Self {
            is_new: current.is_none(),
            others: values,
            example,
            source: value.source,
            is_written,
            name,
            fallback,
            expression,
            on_save: Rc::new(on_save),
            _subscriptions: subscriptions,
        }
    }

    fn expression(&self, cx: &App) -> String {
        if self.is_written {
            return self.expression.read(cx).text(cx).trim().to_owned();
        }
        let value = CustomValue {
            source: self.source.clone(),
            fallback: self.fallback.read(cx).text(cx),
        };
        value.expression()
    }

    /// The name and the expression with what it gives now, or what is wrong with them.
    fn value(&self, cx: &App) -> Result<(String, String, String), String> {
        let name = self.name.read(cx).text(cx).trim().to_owned();
        if !name.is_empty() && !is_custom_value_name(&name) {
            return Err(tr!("Use letters, numbers, - or _, starting with a letter.").to_string());
        }
        if self.others.contains_key(&name) {
            return Err(tr!("Another value already has this name.").to_string());
        }
        let expression = self.expression(cx);
        let mut values = self.others.clone();
        values.insert(name.clone(), expression.clone());
        let used = if name.is_empty() { &expression } else { &name };
        let text = self.example.render(used, &values);
        text.map(|text| (name, expression, text))
            .map_err(|error| error.to_string())
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Ok((name, expression, _)) = self.value(cx) else {
            return;
        };
        if name.is_empty() {
            return;
        }
        cx.emit(DismissEvent);
        let on_save = self.on_save.clone();
        window.defer(cx, move |window, cx| on_save(name, expression, window, cx));
    }

    fn choose_source(&mut self, index: usize, cx: &mut Context<Self>) {
        let first = |formats: &[&str]| formats.first().copied().unwrap_or_default().to_owned();
        self.source = match index {
            0 => ValueSource::Date {
                format: first(&DATE_FORMATS),
            },
            1 => ValueSource::Time {
                format: first(&TIME_FORMATS),
            },
            2 => ValueSource::NoteTitle(Transform::None),
            3 => ValueSource::NoteFolder(Transform::None),
            _ => ValueSource::VaultName(Transform::None),
        };
        cx.notify();
    }

    fn source_choice(&self, cx: &Context<Self>) -> PopUpButton {
        let index = match self.source {
            ValueSource::Date { .. } => 0,
            ValueSource::Time { .. } => 1,
            ValueSource::NoteTitle(_) => 2,
            ValueSource::NoteFolder(_) => 3,
            ValueSource::VaultName(_) => 4,
        };
        let dialog = cx.weak_entity();
        PopUpButton::new("source", tr!("Based on"), SOURCES, index).on_select(
            move |index, _, cx| {
                dialog
                    .update(cx, |dialog, cx| dialog.choose_source(index, cx))
                    .ok();
            },
        )
    }

    /// The formats of a date or a time, each as it looks now. One that the user wrote comes last.
    fn format_choice(
        &self,
        current: &str,
        formats: &[&str],
        assign: fn(String) -> ValueSource,
        cx: &Context<Self>,
    ) -> PopUpButton {
        let mut formats: Vec<_> = formats.iter().map(|format| (*format).to_owned()).collect();
        if !formats.iter().any(|format| format == current) {
            formats.push(current.to_owned());
        }
        let selected = formats.iter().position(|format| format == current);
        let labels: Vec<_> = formats
            .iter()
            .map(|format| {
                let value = CustomValue {
                    source: assign(format.clone()),
                    fallback: String::new(),
                };
                let example = self.example.render(&value.expression(), &self.others);
                example.unwrap_or_else(|_| format.clone())
            })
            .collect();
        let dialog = cx.weak_entity();
        PopUpButton::new(
            "format",
            tr!("Format"),
            labels,
            selected.unwrap_or_default(),
        )
        .on_select(move |index, _, cx| {
            let Some(format) = formats.get(index).cloned() else {
                return;
            };
            dialog
                .update(cx, |dialog, cx| {
                    dialog.source = assign(format);
                    cx.notify();
                })
                .ok();
        })
    }

    fn transform_choice(
        current: Transform,
        assign: fn(Transform) -> ValueSource,
        cx: &Context<Self>,
    ) -> PopUpButton {
        let labels = Transform::ALL.map(|transform| match transform {
            Transform::None => tr!("As It Is"),
            Transform::Lower => tr!("lowercase"),
            Transform::Upper => tr!("UPPERCASE"),
            Transform::Title => tr!("Title Case"),
            Transform::Slug => tr!("slug-case"),
        });
        let selected = Transform::ALL.iter().position(|other| *other == current);
        let dialog = cx.weak_entity();
        PopUpButton::new(
            "transform",
            tr!("Write it as"),
            labels,
            selected.unwrap_or_default(),
        )
        .on_select(move |index, _, cx| {
            let Some(transform) = Transform::ALL.get(index) else {
                return;
            };
            dialog
                .update(cx, |dialog, cx| {
                    dialog.source = assign(*transform);
                    cx.notify();
                })
                .ok();
        })
    }

    fn details(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let (label, choice) = match &self.source {
            ValueSource::Date { format } => {
                let assign = |format| ValueSource::Date { format };
                let choice = self.format_choice(format, &DATE_FORMATS, assign, cx);
                (tr!("Format"), choice)
            }
            ValueSource::Time { format } => {
                let assign = |format| ValueSource::Time { format };
                let choice = self.format_choice(format, &TIME_FORMATS, assign, cx);
                (tr!("Format"), choice)
            }
            ValueSource::NoteTitle(transform) => (
                tr!("Write It As"),
                Self::transform_choice(*transform, ValueSource::NoteTitle, cx),
            ),
            ValueSource::NoteFolder(transform) => (
                tr!("Write It As"),
                Self::transform_choice(*transform, ValueSource::NoteFolder, cx),
            ),
            ValueSource::VaultName(transform) => (
                tr!("Write It As"),
                Self::transform_choice(*transform, ValueSource::VaultName, cx),
            ),
        };
        column(14.)
            .child(labelled(tr!("Based On").as_str(), self.source_choice(cx)))
            .child(labelled(label.as_str(), choice))
            .child(labelled(
                tr!("If It Is Empty, Use").as_str(),
                self.fallback.clone(),
            ))
    }

    fn set_written(&mut self, is_written: bool, cx: &mut Context<Self>) {
        if is_written {
            let expression = self.expression(cx);
            self.expression
                .update(cx, |field, cx| field.set_text(&expression, cx));
        } else if let Some(value) = CustomValue::parse(&self.expression(cx)) {
            self.source = value.source;
            self.fallback
                .update(cx, |field, cx| field.set_text(&value.fallback, cx));
        }
        self.is_written = is_written;
        cx.notify();
    }
}

impl EventEmitter<DismissEvent> for CustomValueDialog {}

impl Focusable for CustomValueDialog {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.name.focus_handle(cx)
    }
}

fn column(gap: f32) -> gpui::Div {
    div().flex().flex_col().gap(px(gap))
}

fn small(text: impl Into<gpui::SharedString>) -> Label {
    Label::new(text).size(LabelSize::Small)
}

fn labelled(label: &'static str, control: impl IntoElement) -> impl IntoElement {
    column(4.)
        .items_start()
        .child(small(label).tone(Tone::Muted))
        .child(div().w_full().flex().child(control))
}

impl Render for CustomValueDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let value = self.value(cx);
        let is_complete = value.as_ref().is_ok_and(|(name, _, _)| !name.is_empty());
        let result = match value {
            Ok((_, _, text)) if text.is_empty() => small(tr!("Becomes nothing")).tone(Tone::Muted),
            Ok((_, _, text)) => small(tr!("Becomes “{text}”")).tone(Tone::Muted),
            Err(problem) => small(problem).tone(Tone::Error),
        };
        let dialog = cx.weak_entity();
        let written = Checkbox::new("written", tr!("Write the expression"), self.is_written)
            .on_toggle(move |is_written, _, cx| {
                dialog
                    .update(cx, |dialog, cx| dialog.set_written(is_written, cx))
                    .ok();
            });
        let details = match self.is_written {
            true => column(4.)
                .child(labelled(
                    tr!("Expression").as_str(),
                    self.expression.clone(),
                ))
                .child(small(HINT).tone(Tone::Muted))
                .into_any_element(),
            false => self.details(cx).into_any_element(),
        };
        let (heading, save) = match self.is_new {
            true => (tr!("New Value"), tr!("Add Value")),
            false => (tr!("Edit Value"), tr!("Save Value")),
        };
        let cancel = Button::new("cancel", tr!("Cancel"))
            .variant(ButtonVariant::Secondary)
            .on_click(cx.listener(|_, _, _, cx| cx.emit(DismissEvent)));
        let save = Button::new("save", save)
            .disabled(!is_complete)
            .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx)));
        column(14.)
            .debug_selector(|| "custom-value".to_owned())
            .w(rems_from_px(WIDTH))
            .max_w_full()
            .p(rems_from_px(20.))
            .child(Label::new(heading).size(LabelSize::Large))
            .child(labelled(tr!("Name").as_str(), self.name.clone()))
            .child(details)
            .child(written)
            .child(result)
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(rems_from_px(8.))
                    .child(cancel)
                    .child(save),
            )
    }
}
