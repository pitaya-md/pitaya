//! The import from Notion. What Notion writes is known only to the crate `notion`, and what comes out
//! of it are notes and files of Pitaya.

mod account;
mod page_tree;
mod services;

use std::{path::PathBuf, sync::Arc};

use gpui::{
    App, AppContext, AsyncWindowContext, Context, DismissEvent, Div, Entity, EventEmitter,
    FocusHandle, Focusable, InteractiveElement, IntoElement, ParentElement, PathPromptOptions,
    Render, StatefulInteractiveElement, Styled, Subscription, Task, WeakEntity, Window, div,
};
use import::{Fitted, ImportError, Progress, Table};
use notes_index::Snapshot;
use notion::{Account, Finding, Import, Source, SourceError, import, import_account};
use settings_ui::DialogHeader;
use sync_ui::VaultSync;
use ui::{
    Button, ButtonVariant, ModalKind, TextField, TextFieldEvent, Toast, ToastKind, rems_from_px,
};
use vault::{Vault, VaultPath};
use workspace::{OpenVault, Workspace};

use crate::parts::{
    self, add_properties, buttons, count, folder_field, frame, heading, imported_title,
    labeled_folder, left_out_lines, muted, problem_line, remove_properties, source_title,
    story_part, tick, typed_folder, vault_and_index,
};

pub(crate) use account::start;
pub use services::NotionServices;
pub(crate) use services::init;

const TITLE: &str = "Import from Notion";
const FAILURE: &str = "The Export Was Not Imported";
const NEW_FOLDER: &str = "Notion";
/// Reading a larger archive takes long enough to wonder whether it goes on.
const LARGE: u64 = 100 << 20;

/// Where a person makes and deletes the connections of their account.
const CONNECTIONS: &str = "https://app.notion.com/developers/connections";

/// Asks for the archive that Notion made and shows what to do with it.
pub(crate) fn choose_archive(_: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>) {
    let options = PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: Some("Choose Export".into()),
    };
    parts::choose(options, FAILURE, open, window, cx);
}

async fn open(archive: PathBuf, workspace: WeakEntity<Workspace>, mut cx: AsyncWindowContext) {
    let size = std::fs::metadata(&archive).map_or(0, |metadata| metadata.len());
    if size > LARGE {
        workspace
            .update(&mut cx, |workspace, cx| {
                let text = "Reading the export from Notion…";
                workspace.show_toast(Toast::new(ToastKind::Info, text), cx);
            })
            .ok();
    }
    let read = cx.background_spawn(async move { Source::read(&archive) });
    let stage = match read.await {
        Ok(source) => Ok(Origin::Archive(Box::new(source))),
        Err(SourceError::NoPages) => Err("This file has no pages of Notion"),
        Err(error) => {
            workspace
                .update(&mut cx, |workspace, cx| {
                    workspace.report(FAILURE, &error, cx);
                })
                .ok();
            return;
        }
    };
    workspace
        .update_in(&mut cx, |workspace, window, cx| {
            show(stage, workspace, window, cx);
        })
        .ok();
}

/// Opens the dialog with what there is to import.
fn show(
    origin: Result<Origin, &'static str>,
    workspace: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    let vault = workspace.vault().clone();
    let this = cx.weak_entity();
    let view = cx.new(|cx| NotionDialog::new(origin, vault, this, window, cx));
    workspace.open_modal(ModalKind::Dialog, TITLE, view, window, cx);
}

/// What was read, and is not a part of the vault yet.
enum Origin {
    Archive(Box<Source>),
    Account {
        account: Box<Account>,
        /// That of the workspace in Notion.
        name: String,
    },
}

impl Origin {
    fn name(&self) -> &str {
        match self {
            Self::Archive(source) => source.name(),
            Self::Account { name, .. } => name,
        }
    }

    fn note_count(&self) -> usize {
        match self {
            Self::Archive(source) => source.note_count(),
            Self::Account { account, .. } => account.note_count(),
        }
    }

    fn attachment_count(&self) -> usize {
        match self {
            Self::Archive(source) => source.attachment_count(),
            Self::Account { account, .. } => account.attachment_count(),
        }
    }

    fn tables(&self) -> Vec<Table> {
        match self {
            Self::Archive(source) => source.tables(),
            Self::Account { account, .. } => account.tables(),
        }
    }

    fn import(
        &self,
        vault: &Vault,
        files: &Snapshot,
        folder: &VaultPath,
        fitted: &[Vec<Fitted>],
        progress: &Progress,
    ) -> Result<Import, ImportError> {
        match self {
            Self::Archive(source) => import(source, vault, files, folder, fitted, progress),
            Self::Account { account, .. } => {
                import_account(account, vault, files, folder, fitted, progress)
            }
        }
    }
}

/// Asks how to import, shows how far that is, and then says what came along.
struct NotionDialog {
    vault: Entity<OpenVault>,
    workspace: WeakEntity<Workspace>,
    folder: Entity<TextField>,
    is_synced: bool,
    stage: Stage,
    focus: FocusHandle,
    _subscription: Subscription,
}

enum Stage {
    /// The archive cannot be used, and the dialog tells how to get one that can.
    Refused(&'static str),
    Options {
        source: Arc<Origin>,
        problem: Option<String>,
    },
    Running {
        source: Arc<Origin>,
        progress: Arc<Progress>,
        _tick: Task<()>,
    },
    Done {
        folder: VaultPath,
        import: Box<Import>,
        is_from_account: bool,
    },
}

impl NotionDialog {
    fn new(
        source: Result<Origin, &'static str>,
        vault: Entity<OpenVault>,
        workspace: WeakEntity<Workspace>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let folder = folder_field(NEW_FOLDER, &vault, window, cx);
        let subscription =
            cx.subscribe_in(&folder, window, |this, _, event, window, cx| match event {
                TextFieldEvent::Submitted => this.start(window, cx),
                TextFieldEvent::Changed => this.show_problem(None, cx),
                TextFieldEvent::Cancelled | TextFieldEvent::Blurred => {}
            });
        cx.on_release(|this, _| {
            if let Stage::Running { progress, .. } = &this.stage {
                progress.cancel();
            }
        })
        .detach();
        Self {
            is_synced: VaultSync::of(&vault, cx).read(cx).is_linked(),
            stage: match source {
                Ok(source) => Stage::Options {
                    source: Arc::new(source),
                    problem: None,
                },
                Err(reason) => Stage::Refused(reason),
            },
            vault,
            workspace,
            folder,
            focus: cx.focus_handle(),
            _subscription: subscription,
        }
    }

    /// Goes back to the options, also from an import that did not work.
    fn show_problem(&mut self, problem: Option<String>, cx: &mut Context<Self>) {
        if let Stage::Options { source, .. } | Stage::Running { source, .. } = &self.stage {
            let source = source.clone();
            self.stage = Stage::Options { source, problem };
            cx.notify();
        }
    }

    fn start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Stage::Options { source, .. } = &self.stage else {
            return;
        };
        let source = source.clone();
        let is_from_account = matches!(*source, Origin::Account { .. });
        let folder = match typed_folder(&self.folder, &self.vault, cx) {
            Ok(folder) => folder,
            Err(problem) => return self.show_problem(Some(problem), cx),
        };
        let services = cx.try_global::<NotionServices>();
        let services = services.filter(|_| is_from_account);
        let imports = services.map(|services| services.imports.clone());
        let progress = Arc::new(Progress::default());
        self.stage = Stage::Running {
            source: source.clone(),
            progress: progress.clone(),
            _tick: tick(cx),
        };
        window.focus(&self.focus, cx);
        cx.notify();

        let (vault, workspace) = (self.vault.clone(), self.workspace.clone());
        cx.spawn_in(window, async move |this, cx| {
            let imported = run(source, folder.clone(), &vault, progress, cx).await;
            let import = match imported {
                Ok(import) => import,
                Err(error) => {
                    let is_cancelled = matches!(error.downcast_ref(), Some(ImportError::Cancelled));
                    let problem = (!is_cancelled).then(|| format!("{error:#}"));
                    this.update(cx, |this, cx| this.show_problem(problem, cx))
                        .ok();
                    return;
                }
            };
            let title = imported_title(&folder, import.notes, import.attachments);
            let shown = this.update(cx, |this, cx| {
                this.stage = Stage::Done {
                    folder,
                    import: Box::new(import),
                    is_from_account,
                };
                cx.notify();
            });
            // Nothing reads the download any more, so it can go, and the key with it.
            if let Some(imports) = imports {
                services::discard(imports, &workspace, cx).await;
            }
            // The dialog closed after the last file was written.
            if shown.is_err() {
                workspace
                    .update(cx, |workspace, cx| {
                        workspace.show_toast(Toast::new(ToastKind::Success, title), cx);
                    })
                    .ok();
            }
        })
        .detach();
    }

    fn refusal(&self, reason: &'static str, cx: &Context<Self>) -> impl IntoElement + use<> {
        const STEPS: [&str; 5] = [
            "In Notion, open the page you want and choose ••• at the top right, then Export.",
            "Under Export format, choose HTML.",
            "Turn on Include subpages.",
            "Choose Export, and wait for the zip file.",
            "Choose that file here, without unpacking it.",
        ];
        let why = "Only the HTML export says what kind of value each property has. To get one:";
        let whole = "For everything at once, choose Settings → General → Export all workspace \
                     content, also as HTML.";
        div()
            .flex()
            .flex_col()
            .gap(rems_from_px(14.))
            .debug_selector(|| "notion.refused".into())
            .child(heading(reason.to_owned()))
            .child(muted(why.to_owned(), cx))
            .child(steps(&STEPS))
            .child(muted(whole.to_owned(), cx))
            .child(
                buttons().child(close_button("Close", cx)).child(
                    Button::new("another", "Choose Another File…").on_click(
                        cx.listener(|this, _, window, cx| this.choose_another(window, cx)),
                    ),
                ),
            )
    }

    fn choose_another(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.emit(DismissEvent);
        self.workspace
            .update(cx, |workspace, cx| choose_archive(workspace, window, cx))
            .ok();
    }

    fn options(
        &self,
        source: &Origin,
        problem: Option<&str>,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let notes = source.note_count();
        let is_archive = matches!(source, Origin::Archive(_));
        let change = is_archive.then(|| {
            Button::new("change", "Change…")
                .variant(ButtonVariant::Ghost)
                .on_click(cx.listener(|this, _, window, cx| this.choose_another(window, cx)))
        });
        let rest = match is_archive {
            true => "Nothing is downloaded.",
            false => {
                "All of it is on this computer now. If you cancel, it waits for a week, and Import \
                 from Notion goes on with it."
            }
        };
        let is_untyped = matches!(source, Origin::Archive(source) if !source.has_types());
        let untyped = is_untyped.then_some(
            "This export is in Markdown & CSV, which does not say the types of properties. Dates, \
             numbers, checkboxes and links are found by their values. Selects, statuses, people and \
             formulas come as text. To have the types, and boards by status, export as HTML.",
        );
        let what = format!(
            "Pages become notes, with their files and the links between them. A database becomes \
             one here, with a note for each of its rows. {rest}"
        );
        let synced = self.is_synced.then(|| {
            let notes = count(notes, "note");
            let what = if source
                .tables()
                .iter()
                .any(|table| !table.columns.is_empty())
            {
                format!("{notes} and the properties of the databases")
            } else {
                notes
            };
            format!(
                "This vault syncs, so {what} will also go to your other devices and to the people \
                 who share it."
            )
        });
        let name = source.name().to_owned();
        div()
            .flex()
            .flex_col()
            .gap(rems_from_px(18.))
            .child(source_title(name, notes, source.attachment_count(), change))
            .child(labeled_folder(&self.folder))
            .child(muted(what, cx))
            .children(untyped.map(|untyped| {
                div()
                    .debug_selector(|| "notion.untyped".into())
                    .child(untyped)
            }))
            .children(synced.map(|synced| div().child(synced)))
            .children(problem.map(|problem| problem_line(problem, cx)))
            .child(
                buttons().child(close_button("Cancel", cx)).child(
                    div().debug_selector(|| "notion.start".into()).child(
                        Button::new("start", "Import")
                            .on_click(cx.listener(|this, _, window, cx| this.start(window, cx))),
                    ),
                ),
            )
    }

    fn done(
        &self,
        folder: &VaultPath,
        import: &Import,
        is_from_account: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let left_out = left_out_lines(&import.left_out);
        let left_out = left_out.into_iter().map(|line| (line, None));
        let findings = import.findings.iter().map(|(finding, count, examples)| {
            let line = format!("{} ({count})", describe(finding));
            (line, Some(examples.join(", ")))
        });
        let title = imported_title(folder, import.notes, import.attachments);
        let databases = (import.databases > 0).then(|| {
            let databases = count(import.databases, "database");
            let detail = match is_from_account {
                true => {
                    "The report lists what became of every property and every view, and has the \
                     formulas."
                }
                false => {
                    "The table of each came along. Other views, filters and sorting are not in the \
                     export. The report lists what became of every property."
                }
            };
            (databases, Some(detail.to_owned()))
        });
        let story = div()
            .flex()
            .flex_col()
            .gap(rems_from_px(16.))
            .pb(rems_from_px(2.))
            .child(heading(title))
            .children(story_part("Databases", databases, cx))
            .children(story_part("Did not come along", left_out, cx))
            .children(story_part("Different here", findings, cx))
            .children(is_from_account.then(|| {
                let text = "Pitaya does not keep your key after the import. If you do not need the \
                            connection any more, delete it in Notion.";
                div()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap(rems_from_px(8.))
                    .child(muted(text.to_owned(), cx))
                    .child(connections_button("Open Connections in Notion"))
            }));
        let report = import.report.clone().map(|report| {
            Button::new("report", "Open Report")
                .variant(ButtonVariant::Secondary)
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.emit(DismissEvent);
                    let report = report.clone();
                    this.workspace
                        .update(cx, |workspace, cx| {
                            workspace.open_path(report, None, window, cx)
                        })
                        .ok();
                }))
        });
        div()
            .min_h_0()
            .flex()
            .flex_col()
            .gap(rems_from_px(14.))
            .debug_selector(|| "notion.done".into())
            .child(div().id("story").min_h_0().overflow_y_scroll().child(story))
            .child(buttons().flex_none().children(report).child(
                Button::new("done", "Done").on_click(cx.listener(|_, _, _, cx| {
                    cx.emit(DismissEvent);
                })),
            ))
    }
}

/// What to do in Notion, one thing after the other.
fn steps(steps: &[&'static str]) -> Div {
    let steps = steps.iter().zip(1..).map(|(step, number)| {
        let place = div().flex_none().w(rems_from_px(14.));
        div()
            .flex()
            .gap(rems_from_px(8.))
            .child(place.child(format!("{number}.")))
            .child(div().flex_1().min_w_0().child(*step))
    });
    div()
        .flex()
        .flex_col()
        .gap(rems_from_px(6.))
        .children(steps)
}

fn connections_button(label: &'static str) -> Button {
    Button::new("connections", label)
        .variant(ButtonVariant::Secondary)
        .on_click(|_, _, cx| cx.open_url(CONNECTIONS))
}

fn close_button(label: &'static str, cx: &Context<NotionDialog>) -> Button {
    Button::new("close", label)
        .variant(ButtonVariant::Ghost)
        .on_click(cx.listener(|_, _, _, cx| cx.emit(DismissEvent)))
}

async fn run(
    source: Arc<Origin>,
    folder: VaultPath,
    vault: &Entity<OpenVault>,
    progress: Arc<Progress>,
    cx: &mut AsyncWindowContext,
) -> anyhow::Result<Import> {
    let (files, index) = vault_and_index(vault, cx).await?;
    let (fitted, added) = add_properties(source.tables(), vault, cx).await?;
    let imported =
        cx.background_spawn(
            async move { source.import(&files, &index, &folder, &fitted, &progress) },
        );
    let imported = imported.await;
    if imported.is_err()
        && let Err(error) = remove_properties(added, vault, cx).await
    {
        log::error!("the properties of an import stayed in the vault: {error:#}");
    }
    Ok(imported?)
}

fn describe(finding: Finding) -> &'static str {
    match finding {
        Finding::Database => "Databases that stayed plain tables, because the export lacks rows",
        Finding::RowsWithoutPage => {
            "Databases with rows that have no page, so their CSV file came too"
        }
        Finding::Relation => "Relations came as links to the related notes",
        Finding::Computed => {
            "Formulas and rollups came as their last value, and are not calculated again"
        }
        Finding::Unit => "Numbers came without their currency or percent sign",
        Finding::WholeDate => "Dates with an hour or an end have them in a second property",
        Finding::UnreadColumn => "Properties that came as text, because some value was not clear",
        Finding::UnknownProperty => "Properties of an unknown type came as text",
        Finding::TextColor => "Colors of text do not come along",
        Finding::MissingFile => "Links to files that Notion did not give",
        Finding::LinkToNotion => "Links to pages that were not imported lead to Notion",
        Finding::NotComputed => "Values that Notion did not calculate are empty",
        Finding::Icon => "Icons that are not emoji do not come along",
        Finding::Block => "Blocks without text, such as buttons, do not come along",
        Finding::View => "Views that are not the same here, which the report explains",
    }
}

impl EventEmitter<DismissEvent> for NotionDialog {}

impl Focusable for NotionDialog {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        match &self.stage {
            Stage::Options { .. } => self.folder.focus_handle(cx),
            _ => self.focus.clone(),
        }
    }
}

impl Render for NotionDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = match &self.stage {
            Stage::Refused(reason) => self.refusal(reason, cx).into_any_element(),
            Stage::Options { source, problem } => self
                .options(source, problem.as_deref(), cx)
                .into_any_element(),
            Stage::Running {
                source, progress, ..
            } => {
                let count = source.note_count() + source.attachment_count();
                let text = format!("{} of {count} files", progress.done());
                parts::running(progress, count, text).into_any_element()
            }
            Stage::Done {
                folder,
                import,
                is_from_account,
            } => self
                .done(folder, import, *is_from_account, cx)
                .into_any_element(),
        };
        let this = cx.weak_entity();
        let header = DialogHeader::new(TITLE, move |_, cx| {
            this.update(cx, |_, cx| cx.emit(DismissEvent)).ok();
        });
        frame(&self.focus, header, content)
    }
}
