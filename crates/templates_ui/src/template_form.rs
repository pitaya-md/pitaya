use std::sync::Arc;

use editor::{Buffer, BufferEvent, Editor};
use gpui::{
    App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable, FontWeight,
    InteractiveElement, IntoElement, ParentElement, Render, SharedString,
    StatefulInteractiveElement, Styled, Subscription, Task, WeakEntity, Window, div,
    prelude::FluentBuilder, px, relative,
};
use jiff::Zoned;
use language::tr;
use markdown_ui::{LivePreview, MarkdownStyle};
use settings_ui::Disclosure;
use templates::{
    Context as Values, Library, NoteRequest, Template, TemplateChanges, TemplateError,
    unknown_values, value_groups,
};
use theme::Theme;
use ui::{
    Button, ButtonVariant, Checkbox, ControlSize, IconName, Label, LabelSize, MenuItem, ModalKind,
    Popover, TextField, TextFieldEvent, ThemeContext, Tone, rems_from_px,
};
use workspace::{Commands, Flushed, SAVE_DELAY, Workspace};

use crate::{
    SHARE_TEMPLATE,
    custom_value_dialog::{CustomValueDialog, CustomValues, Example},
};

/// Says which values in a template do not exist, and what becomes of them.
pub fn unknown_values_note<'a>(
    sources: impl IntoIterator<Item = &'a String>,
    custom: Option<&'a CustomValues>,
) -> Option<SharedString> {
    let names = unknown_values(sources.into_iter().map(String::as_str), custom);
    let names: Vec<_> = names.iter().map(|name| format!("“{name}”")).collect();
    let text = match names.as_slice() {
        [] => return None,
        [name] => tr!(
            "The value {name} does not exist. In the text of a note it stays as written, \
             elsewhere it is left out."
        ),
        names => tr!(
            "These values do not exist: {names}. In the text of a note they stay as written, \
             elsewhere they are left out.",
            names = names.join(", ")
        ),
    };
    Some(text.into())
}

/// What the user typed is on disk.
pub struct TemplateSaved;

/// The user goes back to the list of templates.
pub struct TemplateLeft;

const SIDE_WIDTH: f32 = 280.;
const TEXT_WIDTH: f32 = 684.;
/// How much of a narrow page the fields take.
const MOST_OF_NARROW: f32 = 0.45;

#[derive(Clone, PartialEq)]
pub struct Content {
    name: String,
    description: String,
    folder: String,
    file_name: String,
    asks_name: bool,
    custom: CustomValues,
    body: String,
}

impl Content {
    pub fn of(template: &Template, body: &str) -> Self {
        Self {
            name: template.name.clone(),
            description: template.description.clone().unwrap_or_default(),
            folder: template.target_folder_pattern.clone(),
            file_name: template.file_name_pattern.clone(),
            asks_name: template.ask_name.unwrap_or(true),
            custom: template.custom_placeholders.clone().unwrap_or_default(),
            body: body.to_owned(),
        }
    }
}

/// What a template says, saved while the user types.
pub struct TemplateForm {
    library: Library,
    workspace: WeakEntity<Workspace>,
    template: Template,
    name: Entity<TextField>,
    description: Entity<TextField>,
    folder: Entity<TextField>,
    file_name: Entity<TextField>,
    asks_name: bool,
    custom: CustomValues,
    /// Whether the template has a list of values on disk, or will have one.
    stores_custom: bool,
    body: Entity<Buffer>,
    editor: Entity<Editor>,
    preview: Entity<LivePreview>,
    /// The theme that the text is drawn with.
    theme: Arc<Theme>,
    saved: Content,
    is_unsaved: bool,
    last_save: Task<()>,
    timer: Task<()>,
    /// Where a note from this template would go now.
    example: SharedString,
    /// The values in the template that do not exist.
    unknown: Option<SharedString>,
    example_task: Task<()>,
    /// Whether the fields that few templates need show.
    shows_more: bool,
    is_narrow: bool,
    _subscriptions: [Subscription; 5],
}

impl EventEmitter<TemplateSaved> for TemplateForm {}

impl EventEmitter<TemplateLeft> for TemplateForm {}

impl TemplateForm {
    pub fn new(
        template: Template,
        text: &str,
        library: Library,
        workspace: WeakEntity<Workspace>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut field = |label: &'static str, placeholder: &'static str, value: &str| {
            let field = cx.new(|cx| TextField::new(label, window, cx).placeholder(placeholder));
            field.update(cx, |field, cx| {
                field.set_text(value, cx);
                field.select(0..0, cx);
            });
            field
        };
        let name = field(
            tr!("Template name").as_str(),
            tr!("Name").as_str(),
            &template.name,
        );
        let description = template.description.as_deref().unwrap_or_default();
        let description = field(
            tr!("Description").as_str(),
            tr!("What it is for").as_str(),
            description,
        );
        let folder = field(
            tr!("Folder").as_str(),
            tr!("The vault folder").as_str(),
            &template.target_folder_pattern,
        );
        let file_name = field(
            tr!("File name").as_str(),
            tr!("Note name").as_str(),
            &template.file_name_pattern,
        );
        let body = cx.new(|_| Buffer::new(text));
        let theme = cx.theme().source().clone();
        let style = Arc::new(MarkdownStyle::new(&theme, cx));
        let editor =
            cx.new(|cx| Editor::new(body.clone(), style.editor_style().clone(), window, cx));
        editor.update(cx, |editor, cx| editor.set_name(tr!("Template text"), cx));
        let preview = cx.new(|cx| LivePreview::new(editor.clone(), style, |_| None, cx));
        let on_field =
            |this: &mut Self, _, event: &TextFieldEvent, cx: &mut Context<Self>| match event {
                TextFieldEvent::Changed => this.changed(cx),
                TextFieldEvent::Submitted | TextFieldEvent::Blurred => this.save(cx),
                TextFieldEvent::Cancelled => {}
            };
        let saved = Content::of(&template, text);
        let mut form = Self {
            _subscriptions: [
                cx.subscribe(&name, on_field),
                cx.subscribe(&description, on_field),
                cx.subscribe(&folder, on_field),
                cx.subscribe(&file_name, on_field),
                cx.subscribe(&body, |this, _, BufferEvent::Edited(_), cx| {
                    this.changed(cx)
                }),
            ],
            library,
            workspace,
            asks_name: saved.asks_name,
            custom: saved.custom.clone(),
            stores_custom: template.custom_placeholders.is_some(),
            template,
            name,
            description,
            folder,
            file_name,
            body,
            editor,
            preview,
            theme,
            saved,
            is_unsaved: false,
            last_save: Task::ready(()),
            timer: Task::ready(()),
            example: SharedString::default(),
            unknown: None,
            example_task: Task::ready(()),
            shows_more: false,
            is_narrow: false,
        };
        form.show_example(cx);
        form
    }

    pub fn template(&self) -> &Template {
        &self.template
    }

    /// What is on disk as far as the form knows.
    pub fn saved(&self) -> &Content {
        &self.saved
    }

    pub fn body(&self, cx: &App) -> String {
        self.body.read(cx).snapshot().to_string()
    }

    pub fn is_unsaved(&self) -> bool {
        self.is_unsaved
    }

    fn content(&self, cx: &App) -> Content {
        let text = |field: &Entity<TextField>| field.read(cx).text(cx);
        Content {
            name: text(&self.name),
            description: text(&self.description),
            folder: text(&self.folder),
            file_name: text(&self.file_name),
            asks_name: self.asks_name,
            custom: self.custom.clone(),
            body: self.body(cx),
        }
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        self.is_unsaved = self.content(cx) != self.saved;
        cx.notify();
        if !self.is_unsaved {
            return;
        }
        let timer = cx.background_executor().timer(SAVE_DELAY);
        self.timer = cx.spawn(async move |this, cx| {
            timer.await;
            this.update(cx, |this, cx| {
                this.save(cx);
                this.show_example(cx);
            })
            .ok();
        });
    }

    pub(crate) fn set_narrow(&mut self, is_narrow: bool) {
        self.is_narrow = is_narrow;
    }

    /// The template as the form shows it.
    pub(crate) fn edited(&self, cx: &App) -> Template {
        let content = self.content(cx);
        Template {
            name: content.name,
            description: Some(content.description),
            target_folder_pattern: content.folder,
            file_name_pattern: content.file_name,
            ask_name: Some(content.asks_name),
            custom_placeholders: Some(content.custom),
            ..self.template.clone()
        }
    }

    /// Saves one version after the other, so that an older one never ends up on disk.
    pub fn save(&mut self, cx: &mut Context<Self>) {
        if !self.is_unsaved {
            return;
        }
        let content = self.content(cx);
        let sent = content.clone();
        let changes = TemplateChanges {
            name: Some(content.name).filter(|name| !name.trim().is_empty()),
            description: Some(content.description),
            body: Some(content.body),
            target_folder_pattern: Some(content.folder),
            file_name_pattern: Some(content.file_name),
            custom_placeholders: self.stores_custom.then_some(content.custom),
            ask_name: Some(content.asks_name),
        };
        let id = self.template.id.clone();
        let library = self.library.clone();
        let earlier = std::mem::replace(&mut self.last_save, Task::ready(()));
        self.last_save = cx.spawn(async move |this, cx| {
            earlier.await;
            let saved = cx
                .background_spawn(async move { library.update(&id, &changes, &Zoned::now()) })
                .await;
            this.update(cx, |this, cx| this.finish_save(sent, saved, cx))
                .ok();
        });
    }

    fn finish_save(
        &mut self,
        sent: Content,
        saved: Result<Template, TemplateError>,
        cx: &mut Context<Self>,
    ) {
        match saved {
            Ok(template) => {
                self.template = template;
                self.saved = sent;
                self.changed(cx);
                cx.emit(TemplateSaved);
            }
            Err(error) => {
                self.workspace
                    .update(cx, |workspace, cx| {
                        workspace.report(tr!("The template was not saved").as_str(), &error, cx);
                    })
                    .ok();
            }
        }
    }

    /// Saves everything. The task keeps the form until that is done.
    pub fn flush(&mut self, cx: &mut Context<Self>) -> Task<Flushed> {
        self.save(cx);
        let last = std::mem::replace(&mut self.last_save, Task::ready(()));
        let form = cx.entity();
        cx.spawn(async move |_, cx| {
            last.await;
            form.read_with(cx, |form, _| match form.is_unsaved() {
                true => Flushed::Unsaved,
                false => Flushed::Saved,
            })
        })
    }

    fn show_example(&mut self, cx: &mut Context<Self>) {
        let (library, template) = (self.library.clone(), self.edited(cx));
        let request = NoteRequest {
            title: Some(tr!("New note").to_string()),
            ..NoteRequest::default()
        };
        let body = self.body(cx);
        let preview = cx.background_spawn(async move {
            let unknown = unknown_values_note(
                [
                    &template.target_folder_pattern,
                    &template.file_name_pattern,
                    &body,
                ],
                template.custom_placeholders.as_ref(),
            );
            let preview = library.preview_body(&template, "", &request, &Zoned::now());
            (preview, unknown)
        });
        self.example_task = cx.spawn(async move |this, cx| {
            let (preview, unknown) = preview.await;
            this.update(cx, |this, cx| {
                this.unknown = unknown;
                this.example = match preview {
                    Ok(preview) => tr!("The first note: {path}", path = preview.path),
                    Err(error) => tr!("No note can be made: {error}"),
                }
                .into();
                cx.notify();
            })
            .ok();
        });
    }

    fn insert(&mut self, expression: &str, window: &mut Window, cx: &mut Context<Self>) {
        let range = self.editor.read(cx).selections().primary().range();
        let text = format!("{{{{ {expression} }}}}");
        let end = range.start + text.len();
        let inserted = self
            .body
            .update(cx, |body, cx| body.edit([(range, text)], cx));
        if let Err(error) = inserted {
            log::error!("a value was not inserted in a template: {error}");
            return;
        }
        self.editor.update(cx, |editor, cx| {
            editor.set_selections(editor::Selection::caret(end), cx);
        });
        window.focus(&self.editor.focus_handle(cx), cx);
    }

    fn values_menu(&self, cx: &Context<Self>) -> Popover {
        let form = cx.weak_entity();
        let button = Button::new("values", tr!("Insert Field"))
            .variant(ButtonVariant::Outline)
            .icon(IconName::Braces)
            .size(ControlSize::Small);
        Popover::menu(button, move |menu, _, cx| {
            let Some(this) = form.upgrade() else {
                return menu;
            };
            let template = this.read(cx).edited(cx);
            let now = Zoned::now();
            let groups = value_groups(&Values {
                now: &now,
                vault_name: "",
                vault_path: "",
                template_name: &template.name,
                note_title: tr!("New note").as_str(),
                note_file_name: "",
                note_folder: &template.target_folder_pattern,
                custom: template.custom_placeholders.as_ref(),
            });
            let menu = groups.into_iter().fold(menu, |menu, group| {
                let menu = menu.heading(group.label);
                group.options.into_iter().fold(menu, |menu, option| {
                    let form = form.clone();
                    menu.item(MenuItem::new(option.label, move |window, cx| {
                        form.update(cx, |form, cx| form.insert(&option.expression, window, cx))
                            .ok();
                    }))
                })
            });
            let form = form.clone();
            menu.separator()
                .item(MenuItem::new(tr!("New Field…"), move |window, cx| {
                    form.update(cx, |form, cx| form.ask_for_value(None, window, cx))
                        .ok();
                }))
        })
    }

    /// Asks for a new value, or for what the one with this name stands for.
    fn ask_for_value(&self, name: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let (form, workspace) = (cx.weak_entity(), self.workspace.clone());
        let (template, values) = (self.edited(cx), self.custom.clone());
        window.defer(cx, move |window, cx| {
            let asked = workspace.update(cx, |workspace, cx| {
                let vault = workspace.vault().read(cx).vault();
                let vault_name = vault.location().file_name().unwrap_or_default();
                let example = Example {
                    template,
                    vault_name: vault_name.to_string_lossy().into_owned(),
                };
                let before = name.clone();
                let save = move |name, expression, window: &mut Window, cx: &mut App| {
                    form.update(cx, |form, cx| {
                        form.set_value(before.as_deref(), name, expression, window, cx);
                    })
                    .ok();
                };
                let dialog = cx.new(|cx| {
                    CustomValueDialog::new(name.as_deref(), values, example, save, window, cx)
                });
                workspace.open_modal(
                    ModalKind::Dialog,
                    tr!("Field of a template"),
                    dialog,
                    window,
                    cx,
                );
            });
            asked.ok();
        });
    }

    /// Changes a value in its place, or adds one and puts it in the text.
    fn set_value(
        &mut self,
        before: Option<&str>,
        name: String,
        expression: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.stores_custom = true;
        match before.and_then(|before| self.custom.get_index_of(before)) {
            Some(index) => {
                self.custom.shift_remove_index(index);
                self.custom.shift_insert(index, name, expression);
            }
            None => {
                self.insert(&name, window, cx);
                self.custom.insert(name, expression);
            }
        }
        self.changed(cx);
    }

    fn remove_value(&mut self, name: &str, cx: &mut Context<Self>) {
        self.custom.shift_remove(name);
        self.changed(cx);
    }

    fn own_value(&self, index: usize, name: &str, cx: &Context<Self>) -> impl IntoElement + use<> {
        type Act = fn(&mut TemplateForm, &str, &mut Window, &mut Context<TemplateForm>);
        let (form, name) = (cx.weak_entity(), name.to_owned());
        let button = Button::new(("own-value", index), name.clone())
            .variant(ButtonVariant::Outline)
            .size(ControlSize::Small);
        let selector = format!("own-value-{name}");
        let menu = Popover::menu(button, move |menu, _, _| {
            let item = |label: &'static str, act: Act| {
                let (form, name) = (form.clone(), name.clone());
                MenuItem::new(label, move |window, cx| {
                    form.update(cx, |form, cx| act(form, &name, window, cx))
                        .ok();
                })
            };
            menu.item(item(tr!("Insert").as_str(), |form, name, window, cx| {
                form.insert(name, window, cx);
            }))
            .item(item(tr!("Edit…").as_str(), |form, name, window, cx| {
                form.ask_for_value(Some(name.to_owned()), window, cx);
            }))
            .separator()
            .item(
                item(tr!("Remove").as_str(), |form, name, _, cx| {
                    form.remove_value(name, cx)
                })
                .destructive(),
            )
        });
        div().debug_selector(move || selector).child(menu)
    }

    /// A button for each value that only this template has.
    fn own_values(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        if self.custom.is_empty() {
            return None;
        }
        let names = self.custom.keys().enumerate();
        let values: Vec<_> = names
            .map(|(index, name)| self.own_value(index, name, cx))
            .collect();
        let label = Label::new(tr!("Fields of this template"))
            .size(LabelSize::Small)
            .tone(Tone::Muted);
        let row = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(rems_from_px(6.));
        Some(row.child(label).children(values))
    }
}

impl Focusable for TemplateForm {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.editor.focus_handle(cx)
    }
}

fn labelled(label: &'static str, field: &Entity<TextField>) -> impl IntoElement + use<> {
    div()
        .flex()
        .flex_col()
        .gap(rems_from_px(6.))
        .child(Label::new(label).weight(FontWeight::MEDIUM))
        .child(field.clone())
}

impl TemplateForm {
    fn render_bar(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let back = Button::new("template-back", tr!("Templates"))
            .variant(ButtonVariant::Ghost)
            .size(ControlSize::Small)
            .icon(IconName::ChevronLeft)
            .on_click(cx.listener(|_, _, _, cx| cx.emit(TemplateLeft)));
        let share = Commands::get(SHARE_TEMPLATE, cx).map(|command| {
            let action = command.action().boxed_clone();
            Button::icon_only("template-share", IconName::Users, tr!("Share…"))
                .size(ControlSize::Small)
                .on_click(move |_, window, cx| {
                    window.dispatch_action(action.boxed_clone(), cx);
                })
        });
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(rems_from_px(8.))
            .child(div().flex_1().flex().child(back))
            .child(
                div()
                    .debug_selector(|| "template-values".to_owned())
                    .child(self.values_menu(cx)),
            )
            .children(share)
    }

    fn render_more(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let form = cx.weak_entity();
        let more = self.shows_more.then(|| {
            let asks = Checkbox::new(
                "asks-name",
                tr!("Ask for the name of the note"),
                self.asks_name,
            )
            .on_toggle(move |asks_name, _, cx| {
                form.update(cx, |form, cx| {
                    form.asks_name = asks_name;
                    form.changed(cx);
                })
                .ok();
            });
            div()
                .flex()
                .flex_col()
                .gap(rems_from_px(16.))
                .child(labelled(tr!("Description").as_str(), &self.description))
                .child(asks)
                .children(self.own_values(cx))
        });
        let form = cx.weak_entity();
        let toggle = move |_: &mut Window, cx: &mut App| {
            form.update(cx, |form, cx| {
                form.shows_more = !form.shows_more;
                cx.notify();
            })
            .ok();
        };
        Disclosure::new(
            "template-more",
            tr!("More options"),
            self.shows_more,
            toggle,
        )
        .children(more)
    }

    /// What happens when somebody makes a note from the template.
    fn render_side(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let small = |text: SharedString, tone: Tone| {
            div()
                .text_size(cx.theme().metrics.font_size - px(1.))
                .text_color(tone.color(cx.theme()))
                .child(text)
        };
        let file_name = div()
            .flex()
            .flex_col()
            .gap(rems_from_px(6.))
            .child(labelled(tr!("Note name").as_str(), &self.file_name))
            .child(small(self.example.clone(), Tone::Secondary));
        let unknown = self.unknown.clone();
        div()
            .flex()
            .flex_col()
            .gap(rems_from_px(18.))
            .child(
                Label::new(tr!("When someone uses it"))
                    .size(LabelSize::Small)
                    .tone(Tone::Secondary),
            )
            .child(labelled(tr!("Folder").as_str(), &self.folder))
            .child(file_name)
            .children(unknown.map(|unknown| small(unknown, Tone::Warning)))
            .child(self.render_more(cx))
    }
}

impl Render for TemplateForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().source().clone();
        if !Arc::ptr_eq(&theme, &self.theme) {
            let style = Arc::new(MarkdownStyle::new(&theme, cx));
            self.theme = theme;
            self.preview
                .update(cx, |preview, cx| preview.set_style(style, cx));
        }
        let is_narrow = self.is_narrow;
        let border = cx.theme().colors.border;
        let sides = rems_from_px(if is_narrow { 20. } else { 48. });
        let main = div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .items_center()
            .px(sides)
            .pt(rems_from_px(if is_narrow { 12. } else { 20. }))
            .child(
                div()
                    .size_full()
                    .max_w(rems_from_px(TEXT_WIDTH))
                    .flex()
                    .flex_col()
                    .gap(rems_from_px(14.))
                    .child(self.render_bar(cx))
                    .child(self.name.clone())
                    .child(div().flex_1().min_h_0().child(self.editor.clone())),
            );
        let side = div()
            .id("template-side")
            .flex_none()
            .overflow_y_scroll()
            .border_color(border)
            .map(|side| match is_narrow {
                true => side
                    .w_full()
                    .max_h(relative(MOST_OF_NARROW))
                    .px(sides)
                    .py(rems_from_px(14.))
                    .border_t_1(),
                false => side
                    .w(rems_from_px(SIDE_WIDTH))
                    .h_full()
                    .p(rems_from_px(20.))
                    .border_l_1(),
            })
            .child(self.render_side(cx));
        div()
            .size_full()
            .flex()
            .when(is_narrow, |form| form.flex_col())
            .child(main)
            .child(side)
    }
}
