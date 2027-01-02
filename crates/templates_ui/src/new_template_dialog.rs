use gpui::{
    AppContext, Context, DismissEvent, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, ParentElement, Render, SharedString,
    StatefulInteractiveElement, Styled, Subscription, WeakEntity, Window, div,
};
use jiff::Zoned;
use language::{Text, tr};
use settings_ui::{ChoiceCard, DialogHeader};
use templates::{Library, NewTemplate, Template, TemplateError};
use ui::{Button, ButtonVariant, Label, LabelSize, TextField, TextFieldEvent, Tone, rems_from_px};
use workspace::Workspace;

use crate::{
    actions::{then, with_library},
    templates_page::{Showing, open_templates},
};

const WIDTH: f32 = 520.;

/// The note that a template can take its headings and properties from.
pub struct SourceNote {
    pub name: String,
    pub text: String,
    pub folder: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Start {
    Note,
    Blank,
    Copy,
}

/// Asks for the name of a new template and what it starts from.
pub struct NewTemplateDialog {
    workspace: WeakEntity<Workspace>,
    name: Entity<TextField>,
    folder: Entity<TextField>,
    note: Option<SourceNote>,
    copied: Option<Template>,
    start: Start,
    _subscriptions: [Subscription; 2],
}

impl NewTemplateDialog {
    pub fn new(
        name: &str,
        note: Option<SourceNote>,
        copied: Option<Template>,
        workspace: WeakEntity<Workspace>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let field = cx.new(|cx| {
            TextField::new(tr!("Template name"), window, cx)
                .placeholder(tr!("Name of the template"))
        });
        field.update(cx, |field, cx| field.set_text(name, cx));
        let folder = cx.new(|cx| {
            TextField::new(tr!("Folder"), window, cx).placeholder(tr!("The vault folder"))
        });
        let subscriptions = [&field, &folder].map(|field| {
            cx.subscribe_in(field, window, |this, _, event, window, cx| match event {
                TextFieldEvent::Submitted => this.submit(window, cx),
                TextFieldEvent::Changed => cx.notify(),
                TextFieldEvent::Cancelled | TextFieldEvent::Blurred => {}
            })
        });
        let start = match &note {
            Some(_) => Start::Note,
            None => Start::Blank,
        };
        let mut dialog = Self {
            workspace,
            name: field,
            folder,
            note,
            copied,
            start,
            _subscriptions: subscriptions,
        };
        dialog.start_from(start, cx);
        dialog
    }

    fn start_from(&mut self, start: Start, cx: &mut Context<Self>) {
        self.start = start;
        let folder = match start {
            Start::Note => self.note.as_ref().map(|note| note.folder.clone()),
            Start::Blank => None,
            Start::Copy => {
                let copied = self.copied.as_ref();
                copied.map(|copied| copied.target_folder_pattern.clone())
            }
        };
        let folder = folder.unwrap_or_default();
        self.folder
            .update(cx, |field, cx| field.set_text(&folder, cx));
        cx.notify();
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.name.read(cx).text(cx).trim().to_owned();
        if name.is_empty() {
            return;
        }
        let folder = self.folder.read(cx).text(cx).trim().to_owned();
        let note = self.note.take_if(|_| self.start == Start::Note);
        let copied = self.copied.take_if(|_| self.start == Start::Copy);
        let workspace = self.workspace.clone();
        cx.emit(DismissEvent);
        window.defer(cx, move |window, cx| {
            workspace
                .update(cx, |workspace, cx| {
                    let create =
                        move |library: &Library| create(name, folder, note, copied, library);
                    then(
                        with_library(workspace, create, cx),
                        tr!("The template was not made"),
                        window,
                        cx,
                        |template, workspace, window, cx| {
                            open_templates(
                                Some(&template.id),
                                Showing::Text,
                                workspace,
                                window,
                                cx,
                            );
                        },
                    );
                })
                .ok();
        });
    }

    fn choice(
        &self,
        start: Start,
        id: &'static str,
        title: impl Into<SharedString>,
        description: Text,
        cx: &Context<Self>,
    ) -> ChoiceCard {
        let this = cx.weak_entity();
        ChoiceCard::new(id, title, description, self.start == start).on_choose(move |_, cx| {
            this.update(cx, |this, cx| this.start_from(start, cx)).ok();
        })
    }
}

fn create(
    name: String,
    folder: String,
    note: Option<SourceNote>,
    copied: Option<Template>,
    library: &Library,
) -> Result<Template, TemplateError> {
    let now = Zoned::now();
    if let Some(note) = note {
        return library.create_from_note(&name, &note.text, &folder, &now);
    }
    let new = match copied {
        Some(copied) => NewTemplate {
            body: library.body(&copied)?,
            description: copied.description.unwrap_or_default(),
            file_name_pattern: Some(copied.file_name_pattern),
            custom_placeholders: copied.custom_placeholders,
            ask_name: copied.ask_name,
            ..NewTemplate::default()
        },
        None => NewTemplate {
            file_name_pattern: Some("{{ note.title }}".to_owned()),
            ask_name: Some(true),
            ..NewTemplate::default()
        },
    };
    let new = NewTemplate {
        name,
        target_folder_pattern: folder,
        ..new
    };
    library.create(new, &now)
}

impl EventEmitter<DismissEvent> for NewTemplateDialog {}

impl Focusable for NewTemplateDialog {
    fn focus_handle(&self, cx: &gpui::App) -> FocusHandle {
        self.name.focus_handle(cx)
    }
}

impl Render for NewTemplateDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let is_complete = !self.name.read(cx).text(cx).trim().is_empty();
        let this = cx.weak_entity();
        let header = DialogHeader::new(tr!("New Template"), move |_, cx| {
            this.update(cx, |_, cx| cx.emit(DismissEvent)).ok();
        });
        let cancel = Button::new("cancel", tr!("Cancel"))
            .variant(ButtonVariant::Ghost)
            .on_click(cx.listener(|_, _, _, cx| cx.emit(DismissEvent)));
        let create = Button::new("confirm", tr!("Create Template"))
            .disabled(!is_complete)
            .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx)));
        let note = self.note.as_ref().map(|note| {
            self.choice(
                Start::Note,
                "start-note",
                tr!("This note: {name}", name = note.name),
                tr!("Keeps the headings and the properties. The text you wrote stays out."),
                cx,
            )
        });
        let blank = self.choice(
            Start::Blank,
            "start-blank",
            tr!("A blank page"),
            tr!("Only the title and nothing else."),
            cx,
        );
        let copied = self.copied.as_ref().map(|copied| {
            self.choice(
                Start::Copy,
                "start-copy",
                tr!("A copy of {name}", name = copied.name),
                tr!("Duplicates a template you have, for you to change."),
                cx,
            )
        });
        let small = |text: Text| {
            Label::new(text)
                .size(LabelSize::Small)
                .tone(Tone::Secondary)
        };
        div()
            .id("new-template")
            .w(rems_from_px(WIDTH))
            .max_w_full()
            .max_h_full()
            .overflow_y_scroll()
            .p(rems_from_px(20.))
            .flex()
            .flex_col()
            .gap(rems_from_px(16.))
            .child(header)
            .child(self.name.clone())
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(rems_from_px(8.))
                    .child(small(tr!("Start from")))
                    .children(note)
                    .child(blank)
                    .children(copied),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(rems_from_px(16.))
                    .child(Label::new(tr!("Notes go to")))
                    .child(div().w(rems_from_px(220.)).child(self.folder.clone())),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(rems_from_px(8.))
                    .child(
                        div()
                            .flex_1()
                            .child(small(tr!("You can change all of it later."))),
                    )
                    .child(cancel)
                    .child(create),
            )
    }
}
