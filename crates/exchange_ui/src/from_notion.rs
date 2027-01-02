//! The import from Notion. What Notion writes is known only to the crate `notion`, and what comes out
//! of it are notes and files of Pitaya.

mod account;
mod page_tree;
mod services;

use language::{Text, tr};
use std::{path::PathBuf, sync::Arc};

use gpui::{
    App, AppContext, AsyncApp, AsyncWindowContext, Context, DismissEvent, Div, Entity,
    EventEmitter, FocusHandle, Focusable, InteractiveElement, IntoElement, ParentElement,
    PathPromptOptions, Render, Styled, Subscription, WeakEntity, Window, div,
};
use import::{Fitted, Import, ImportError, Progress, Table, Target};
use notion::{Account, Source, SourceError, import, import_account};
use settings_ui::DialogHeader;
use sync_ui::VaultSync;
use ui::{
    Button, ButtonVariant, ModalKind, TextField, TextFieldEvent, Toast, ToastKind, dialog_buttons,
    rems_from_px,
};
use vault::VaultPath;
use workspace::{OpenVault, Workspace};

use crate::{
    apps::OtherApp,
    job::{Job, Origin, Phase},
    outcome::Outcome,
    parts::{
        self, add_properties, folder_field, frame, heading, labeled_folder, muted, problem_line,
        remove_properties, source_title, typed_folder,
    },
};

pub(crate) use account::start;
pub use services::NotionServices;
pub(crate) use services::init;

const APP: &str = "Notion";
const TITLE: Text = tr!("Import from Notion");
const FAILURE: Text = tr!("The Export Was Not Imported");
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
        prompt: Some(tr!("Choose Export").into()),
    };
    parts::choose(options, FAILURE, open, window, cx);
}

async fn open(archive: PathBuf, workspace: WeakEntity<Workspace>, mut cx: AsyncWindowContext) {
    let size = std::fs::metadata(&archive).map_or(0, |metadata| metadata.len());
    if size > LARGE {
        workspace
            .update(&mut cx, |workspace, cx| {
                let text = tr!("Reading the export from Notion…");
                workspace.show_toast(Toast::new(ToastKind::Info, text), cx);
            })
            .ok();
    }
    let read = cx.background_spawn(async move { Source::read(&archive) });
    let stage = match read.await {
        Ok(source) => Ok(Arc::new(source)),
        Err(SourceError::NoPages) => Err(tr!("This file has no pages of Notion")),
        Err(error) => {
            workspace
                .update(&mut cx, |workspace, cx| {
                    workspace.report(FAILURE, &error, cx);
                })
                .ok();
            return;
        }
    };
    let earlier = earlier_folder(&workspace, &mut cx).await;
    workspace
        .update_in(&mut cx, |workspace, window, cx| {
            let vault = workspace.vault().clone();
            let this = cx.weak_entity();
            let view = cx.new(|cx| NotionDialog::new(stage, earlier, vault, this, window, cx));
            workspace.open_modal(ModalKind::Dialog, TITLE, view, window, cx);
        })
        .ok();
}

/// An export and an account have the same ids, so what came from the one does not come again from the
/// other.
fn origin() -> Origin {
    Origin {
        record: "notion",
        source: String::new(),
    }
}

async fn earlier_folder(
    workspace: &WeakEntity<Workspace>,
    cx: &mut AsyncWindowContext,
) -> Option<VaultPath> {
    let vault = workspace.read_with(cx, |workspace, _| workspace.vault().downgrade());
    origin().earlier_folder(&vault.ok()?, cx).await
}

/// What was read, and is not a part of the vault yet.
enum Pages {
    Archive(Arc<Source>),
    Account(Box<Account>),
}

impl Pages {
    fn tables(&self) -> Vec<Table> {
        match self {
            Self::Archive(source) => source.tables(),
            Self::Account(account) => account.tables(),
        }
    }

    fn import(&self, fitted: &[Vec<Fitted>], target: &Target) -> Result<Import, ImportError> {
        match self {
            Self::Archive(source) => import(source, fitted, target),
            Self::Account(account) => import_account(account, fitted, target),
        }
    }
}

/// Asks how to import an export.
struct NotionDialog {
    vault: Entity<OpenVault>,
    workspace: WeakEntity<Workspace>,
    folder: Entity<TextField>,
    /// That of an import before.
    earlier: Option<VaultPath>,
    /// Without it the archive cannot be used, and the dialog tells how to get one that can.
    source: Result<Arc<Source>, Text>,
    problem: Option<String>,
    focus: FocusHandle,
    _subscription: Subscription,
}

impl NotionDialog {
    fn new(
        source: Result<Arc<Source>, Text>,
        earlier: Option<VaultPath>,
        vault: Entity<OpenVault>,
        workspace: WeakEntity<Workspace>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let folder = folder_field(APP, earlier.as_ref(), &vault, window, cx);
        let subscription = cx.subscribe(&folder, |this, _, event, cx| match event {
            TextFieldEvent::Submitted => this.start(cx),
            TextFieldEvent::Changed => this.show_problem(None, cx),
            TextFieldEvent::Cancelled | TextFieldEvent::Blurred => {}
        });
        Self {
            source,
            earlier,
            vault,
            workspace,
            folder,
            problem: None,
            focus: cx.focus_handle(),
            _subscription: subscription,
        }
    }

    fn show_problem(&mut self, problem: Option<String>, cx: &mut Context<Self>) {
        self.problem = problem;
        cx.notify();
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        let Ok(source) = self.source.clone() else {
            return;
        };
        let folder = typed_folder(&self.folder, self.earlier.as_ref(), &self.vault, cx);
        let started = folder.and_then(|folder| {
            let progress = Arc::new(Progress::default());
            let phase = Phase::Files(progress.clone());
            let run = async move |job: Job, cx: &mut AsyncApp| {
                let import = bring(&job, Pages::Archive(source), folder, progress, cx).await?;
                Ok(outcome(&import, false))
            };
            Job::start(APP, phase, &self.vault, self.workspace.clone(), run, cx)
        });
        match started {
            Ok(()) => cx.emit(DismissEvent),
            Err(problem) => self.show_problem(Some(problem), cx),
        }
    }

    fn refusal(&self, reason: Text, cx: &Context<Self>) -> impl IntoElement + use<> {
        const STEPS: [Text; 5] = [
            tr!("In Notion, open the page you want and choose ••• at the top right, then Export."),
            tr!("Under Export format, choose HTML."),
            tr!("Turn on Include subpages."),
            tr!("Choose Export, and wait for the zip file."),
            tr!("Choose that file here, without unpacking it."),
        ];
        let why =
            tr!("Only the HTML export says what kind of value each property has. To get one:");
        let whole = tr!(
            "For everything at once, choose Settings → General → Export all workspace content, \
             also as HTML."
        );
        div()
            .flex()
            .flex_col()
            .gap(rems_from_px(14.))
            .debug_selector(|| "notion.refused".into())
            .child(heading(reason))
            .child(muted(why, cx))
            .child(steps(&STEPS))
            .child(muted(whole, cx))
            .child(
                dialog_buttons()
                    .child(close_button(tr!("Close"), cx))
                    .child(
                        Button::new("another", tr!("Choose Another File…")).on_click(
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

    fn options(&self, source: &Source, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let notes = source.note_count();
        let change = Button::new("change", tr!("Change…"))
            .variant(ButtonVariant::Ghost)
            .on_click(cx.listener(|this, _, window, cx| this.choose_another(window, cx)));
        let untyped = (!source.has_types()).then_some(tr!(
            "This export is in Markdown & CSV, which does not say the types of properties. \
             Dates, numbers, checkboxes and links are found by their values. Selects, statuses, \
             people and formulas come as text. To have the types, and boards by status, export \
             as HTML."
        ));
        let what = tr!(
            "Pages become notes, with their files and the links between them. A database becomes \
             one here, with a note for each of its rows. Nothing is downloaded, and you can go \
             on working while the notes come."
        );
        let mut tables = source.tables().into_iter();
        let coming = match tables.any(|table| !table.columns.is_empty()) {
            true => tr!(
                "{notes} and the properties of the databases",
                notes = crate::parts::notes(notes)
            ),
            false => crate::parts::notes(notes),
        };
        let name = source.name().to_owned();
        div()
            .flex()
            .flex_col()
            .gap(rems_from_px(18.))
            .child(source_title(
                OtherApp::Notion,
                name,
                notes,
                source.attachment_count(),
                Some(change),
                cx,
            ))
            .child(labeled_folder(&self.folder))
            .child(muted(what, cx))
            .children(untyped.map(|untyped| {
                div()
                    .debug_selector(|| "notion.untyped".into())
                    .child(untyped.as_str())
            }))
            .children(synced_line(&coming, &self.vault, cx))
            .children(
                self.problem
                    .as_ref()
                    .map(|problem| problem_line(problem, cx)),
            )
            .child(
                dialog_buttons()
                    .child(close_button(tr!("Cancel"), cx))
                    .child(
                        div().debug_selector(|| "notion.start".into()).child(
                            Button::new("start", tr!("Import"))
                                .on_click(cx.listener(|this, _, _, cx| this.start(cx))),
                        ),
                    ),
            )
    }
}

/// Says who else gets the notes, when the vault syncs.
fn synced_line(coming: &str, vault: &Entity<OpenVault>, cx: &mut App) -> Option<Div> {
    let is_synced = VaultSync::of(vault, cx).read(cx).is_linked();
    is_synced.then(|| {
        div().child(tr!(
            "This vault syncs, so {coming} will also go to your other devices and to the people \
             who share it."
        ))
    })
}

fn outcome(import: &Import, is_from_account: bool) -> Outcome {
    let mut outcome = Outcome::of(import);
    if import.databases > 0 {
        let detail = match is_from_account {
            true => {
                tr!(
                    "The report lists what became of every property and every view, and has the \
                     formulas."
                )
            }
            false => {
                tr!(
                    "The table of each came along. Other views, filters and sorting are not in \
                     the export. The report lists what became of every property."
                )
            }
        };
        let line = (
            {
                let count = import.databases;
                tr!(count, one: "{count} database", other: "{count} databases")
            },
            Some(detail.into()),
        );
        outcome.parts.insert(0, (tr!("Databases"), vec![line]));
    }
    outcome
}

/// What to do in Notion, one thing after the other.
fn steps(steps: &[Text]) -> Div {
    let steps = steps.iter().zip(1..).map(|(step, number)| {
        let place = div().flex_none().w(rems_from_px(14.));
        div()
            .flex()
            .gap(rems_from_px(8.))
            .child(place.child(format!("{number}.")))
            .child(div().flex_1().min_w_0().child(step.as_str()))
    });
    div()
        .flex()
        .flex_col()
        .gap(rems_from_px(6.))
        .children(steps)
}

fn connections_button(label: Text) -> Button {
    Button::new("connections", label)
        .variant(ButtonVariant::Secondary)
        .on_click(|_, _, cx| cx.open_url(CONNECTIONS))
}

fn close_button(label: Text, cx: &Context<NotionDialog>) -> Button {
    Button::new("close", label)
        .variant(ButtonVariant::Ghost)
        .on_click(cx.listener(|_, _, _, cx| cx.emit(DismissEvent)))
}

/// Writes the pages into the vault, with the properties that their databases need.
async fn bring(
    job: &Job,
    pages: Pages,
    folder: VaultPath,
    progress: Arc<Progress>,
    cx: &mut AsyncApp,
) -> anyhow::Result<Import> {
    let target = job.target(&origin(), folder, progress, cx).await?;
    let (fitted, added) = add_properties(pages.tables(), &job.vault()?, cx).await?;
    let imported = cx.background_spawn(async move { pages.import(&fitted, &target) });
    let imported = imported.await;
    let has_come = |import: &Import| import.notes + import.attachments + import.here > 0;
    if !imported.as_ref().is_ok_and(has_come)
        && let Ok(vault) = job.vault()
        && let Err(error) = remove_properties(added, &vault, cx).await
    {
        log::error!("the properties of an import stayed in the vault: {error:#}");
    }
    Ok(imported?)
}

impl EventEmitter<DismissEvent> for NotionDialog {}

impl Focusable for NotionDialog {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        match &self.source {
            Ok(_) => self.folder.focus_handle(cx),
            Err(_) => self.focus.clone(),
        }
    }
}

impl Render for NotionDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = match self.source.clone() {
            Err(reason) => self.refusal(reason, cx).into_any_element(),
            Ok(source) => self.options(&source, cx).into_any_element(),
        };
        let this = cx.weak_entity();
        let header = DialogHeader::new(TITLE, move |_, cx| {
            this.update(cx, |_, cx| cx.emit(DismissEvent)).ok();
        });
        frame(&self.focus, header, content)
    }
}
