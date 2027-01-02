use gpui::{App, AppContext, Context, Task, Window};
use jiff::Zoned;
use language::{Text, tr};
use live_index::title;
use properties::{PropertyTypes, VaultSchema};
use property_ui::read_schema;
use templates::{DailyNotes, Library, NoteRequest, Template, TemplateError};
use ui::ModalKind;
use vault::{Vault, VaultPath};
use workspace::{Document, Workspace};

use crate::{
    VaultTemplates,
    name_dialog::{NameDialog, Names},
    new_template_dialog::{NewTemplateDialog, SourceNote},
};

/// The properties that new notes get by themselves. Without a readable file they get none.
fn schema(vault: &Vault) -> VaultSchema {
    read_schema(vault, &PropertyTypes::default()).unwrap_or_else(|error| {
        log::warn!("a new note gets no properties of its own: {error}");
        VaultSchema::default()
    })
}

/// Runs what reads and writes templates in the background.
pub fn with_library<R: Send + 'static>(
    workspace: &Workspace,
    action: impl FnOnce(&Library) -> Result<R, TemplateError> + Send + 'static,
    cx: &mut App,
) -> Task<Result<R, TemplateError>> {
    let library = library(workspace, cx);
    cx.background_spawn(async move { action(&library) })
}

pub fn library(workspace: &Workspace, cx: &mut App) -> Library {
    let templates = VaultTemplates::of(workspace.vault(), cx);
    templates.read(cx).library().clone()
}

/// Goes on in the workspace with the result, or shows why there is none.
pub fn then<R: 'static>(
    task: Task<Result<R, TemplateError>>,
    failure: Text,
    window: &Window,
    cx: &mut Context<Workspace>,
    next: impl FnOnce(R, &mut Workspace, &mut Window, &mut Context<Workspace>) + 'static,
) {
    cx.spawn_in(window, async move |workspace, cx| {
        let result = task.await;
        workspace
            .update_in(cx, |workspace, window, cx| match result {
                Ok(result) => next(result, workspace, window, cx),
                Err(error) => workspace.report(failure.as_str(), &error, cx),
            })
            .ok();
    })
    .detach();
}

fn open_at_end(
    path: VaultPath,
    workspace: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    workspace.open_path(path, Some(usize::MAX..usize::MAX), window, cx);
}

/// Opens the note of today, and makes it first when there is none.
pub fn open_daily_note(
    workspace: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    let vault = workspace.vault().read(cx);
    let settings = &vault.settings(cx).daily_notes;
    let settings = DailyNotes {
        folder: settings.folder.to_string(),
        format: settings.format.as_str().to_owned(),
        template_id: settings.template.to_string(),
    };
    let files = vault.vault().clone();
    let note = with_library(
        workspace,
        move |library| library.daily_note(&settings, &schema(&files), &Zoned::now()),
        cx,
    );
    let failure = tr!("The daily note could not be opened");
    then(
        note,
        failure,
        window,
        cx,
        |note, workspace, window, cx| match note.is_new {
            true => open_at_end(note.path, workspace, window, cx),
            false => workspace.open_path(note.path, None, window, cx),
        },
    );
}

/// Makes a note from a template. It asks for the name and the folder, unless the template says not
/// to.
pub fn new_note(
    template: Template,
    workspace: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    if template.ask_name == Some(false) {
        create_note(template, NoteRequest::default(), workspace, window, cx);
        return;
    }
    let shown = template.clone();
    let preview = with_library(
        workspace,
        move |library| library.preview(&shown, &NoteRequest::default(), &Zoned::now()),
        cx,
    );
    let failure = tr!("The template could not be used");
    then(
        preview,
        failure,
        window,
        cx,
        move |preview, workspace, window, cx| {
            let folder = preview.path.parent().unwrap_or_else(VaultPath::root);
            let handle = cx.weak_entity();
            let name = template.name.clone();
            let dialog = cx.new(|cx| {
                let heading = tr!("New “{name}” Note");
                let dialog = NameDialog::new(heading, tr!("Create Note"), name, window, cx);
                let dialog = dialog.folder(folder.as_str(), cx);
                dialog.on_confirm(move |names: Names, window, cx| {
                    let request = NoteRequest {
                        title: Some(names.name),
                        folder: names.folder,
                        file_name: None,
                    };
                    handle
                        .update(cx, |workspace, cx| {
                            create_note(template.clone(), request, workspace, window, cx);
                        })
                        .ok();
                })
            });
            workspace.open_modal(ModalKind::Dialog, tr!("New note"), dialog, window, cx);
        },
    );
}

fn create_note(
    template: Template,
    request: NoteRequest,
    workspace: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    let files = workspace.vault().read(cx).vault().clone();
    let note = with_library(
        workspace,
        move |library| library.create_note(&template, &request, &schema(&files), &Zoned::now()),
        cx,
    );
    then(note, tr!("The note was not made"), window, cx, open_at_end);
}

/// Puts the text of a template at the cursor of the open note, and adds the properties that the
/// note does not have.
pub fn insert_template(
    template: Template,
    workspace: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    let Some(note) = workspace.pane().read(cx).active_note() else {
        return;
    };
    let name = title(note.read(cx).document().read(cx).path()).to_owned();
    let insertion = with_library(
        workspace,
        move |library| library.insertion(&template, &name, &Zoned::now()),
        cx,
    );
    let failure = tr!("The template was not inserted");
    then(
        insertion,
        failure,
        window,
        cx,
        move |insertion, workspace, _, cx| {
            let buffer = note.read(cx).document().read(cx).buffer().clone();
            let selection = note.read(cx).editor().read(cx).selections().primary();
            let text = buffer.read(cx).snapshot().to_string();
            let patch = match insertion.patch(&text, selection.range().start) {
                Ok(patch) => patch,
                Err(error) => return workspace.report(failure.as_str(), &error, cx),
            };
            let replacements = patch.replacements().iter();
            let edits: Vec<_> = replacements
                .map(|replacement| (replacement.range.clone(), replacement.text.clone()))
                .collect();
            let edited = buffer.update(cx, |buffer, cx| buffer.edit(edits, cx));
            if let Err(error) = edited {
                workspace.report(failure.as_str(), &error, cx);
            }
        },
    );
}

/// Asks for the name of a new template, which can start from the open note.
pub fn new_template(workspace: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>) {
    let note = workspace.pane().read(cx).active_note().map(|note| {
        let document = note.read(cx).document().read(cx);
        source_note(document, cx)
    });
    ask_for_template("", note, workspace, window, cx);
}

fn source_note(document: &Document, cx: &App) -> SourceNote {
    let path = document.path();
    SourceNote {
        name: title(path).to_owned(),
        text: document.buffer().read(cx).snapshot().to_string(),
        folder: path.parent().unwrap_or_else(VaultPath::root).to_string(),
    }
}

/// Makes a template with the headings and the properties of a note.
pub fn save_as_template(
    workspace: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    let Some(note) = workspace.target(window, cx).filter(VaultPath::is_markdown) else {
        return;
    };
    let document = workspace
        .vault()
        .clone()
        .update(cx, |vault, cx| vault.open_document(&note, cx));
    cx.spawn_in(window, async move |workspace, cx| {
        let document = document.await;
        workspace
            .update_in(cx, |workspace, window, cx| match document {
                Ok(document) => {
                    let note = source_note(document.read(cx), cx);
                    let name = note.name.clone();
                    ask_for_template(&name, Some(note), workspace, window, cx);
                }
                Err(error) => {
                    workspace.report(tr!("The note could not be read").as_str(), &error, cx)
                }
            })
            .ok();
    })
    .detach();
}

fn ask_for_template(
    name: &str,
    note: Option<SourceNote>,
    workspace: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    let name = name.to_owned();
    let latest = with_library(
        workspace,
        |library| {
            let templates = library.templates()?.into_iter();
            Ok(templates.max_by(|left, right| left.last_used_at.cmp(&right.last_used_at)))
        },
        cx,
    );
    let failure = tr!("The templates could not be read");
    then(
        latest,
        failure,
        window,
        cx,
        move |latest, workspace, window, cx| {
            let handle = cx.weak_entity();
            let dialog =
                cx.new(|cx| NewTemplateDialog::new(&name, note, latest, handle, window, cx));
            workspace.open_modal(ModalKind::Dialog, tr!("New template"), dialog, window, cx);
        },
    );
}
