//! Renames and moves of files that keep the links of the vault right.
//!
//! Every rename in the app comes here through the workspace's [`FileMover`]. When links in other
//! notes need another text, the user is asked first and can take it back later.

mod report;

use std::{rc::Rc, sync::Arc};

use anyhow::Result;
use gpui::{
    App, AppContext, AsyncApp, AsyncWindowContext, Context, Entity, EntityId, Global, Task,
    WeakEntity, Window,
};
use language::{Text, tr};
use live_index::{LiveIndex, LiveIndexEvent, title};
use note_edit::{MOST_TRIES, Progress, save_open_notes};
use notes_index::{Moves, RenameError, RenamePlan, RenameReport, interrupted_moves};
use ui::{Alert, AlertButton, ButtonRole, ModalKind, Toast, ToastKind, show_alert};
use vault::VaultPath;
use workspace::{
    Command, Commands, FileMove, FileMover, FileMoves, HeldError, IdTaken, MenuName, OpenVault,
    Workspace,
};

use report::Undo;
pub use report::{LeftLink, RenameReportView};

language::translations!();

/// Has every rename in the app keep links right. Call it after `workspace::init`.
pub fn init(cx: &mut App) -> Result<(), IdTaken> {
    row_list::init(cx);
    cx.set_global(FileMover {
        move_files: Rc::new(|workspace, moves, window, cx| rename(workspace, moves, window, cx)),
        interrupted: |vault| {
            let moves = interrupted_moves(vault).unwrap_or_else(|error| {
                log::error!("the files of an unfinished rename are not known: {error}");
                Vec::new()
            });
            moves.into_iter().map(|step| (step.from, step.to)).collect()
        },
    });
    cx.observe_new::<Workspace>(|workspace, window, cx| {
        let Some(window) = window else {
            return;
        };
        let index = LiveIndex::of(workspace.vault(), cx);
        cx.subscribe_in(&index, window, |workspace, _, event, window, cx| {
            let LiveIndexEvent::RenameResumed(report) = event;
            show_resumed(workspace, report, window, cx);
        })
        .detach();
    })
    .detach();
    let undo = Command::in_workspace("file.undo-rename", tr!("Undo Rename"), |_, window, cx| {
        undo(window, cx);
    });
    Commands::register(tr!("File"), [undo.menu(MenuName::File, 4)], cx)
}

#[derive(Default)]
struct Renames {
    is_running: bool,
    /// What takes the last one back, in the window where it was.
    undo: Option<(EntityId, Rename)>,
}

impl Global for Renames {}

/// Renames or moves files and folders, and asks once before it changes the links to them. True when
/// they moved. The rename stops when the task is dropped, unlike with [`Workspace::move_files`].
fn rename(
    workspace: &Workspace,
    moves: FileMoves,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Task<bool> {
    let files = workspace.vault().read(cx).files();
    let FileMoves { steps, is_undo } = moves;
    let moves = steps
        .iter()
        .map(|FileMove { from, to }| Moves::new(from.clone(), to.clone(), files));
    let Some(moves) = Moves::all(moves) else {
        return Task::ready(false);
    };
    let rename = Rename {
        steps,
        moves,
        is_undo,
    };
    rename.start(window, cx)
}

/// Moves a file and changes the links to it, without a question. For a move that is part of
/// something that the person has agreed to.
pub async fn move_file(
    open: &Entity<OpenVault>,
    from: VaultPath,
    to: VaultPath,
    cx: &mut AsyncApp,
) -> Result<RenameReport> {
    let mut tries = 0;
    loop {
        tries += 1;
        let moved = move_once(open, &from, &to, cx).await;
        if tries < MOST_TRIES && moved.as_ref().is_err_and(is_unsaved) {
            continue;
        }
        let report = moved?;
        open.update(cx, |_, cx| OpenVault::tell_renamed(from, to, cx));
        return Ok(report);
    }
}

async fn move_once(
    open: &Entity<OpenVault>,
    from: &VaultPath,
    to: &VaultPath,
    cx: &mut AsyncApp,
) -> Result<RenameReport> {
    let everything = vec![VaultPath::root()];
    let saved = open.update(cx, |vault, cx| {
        vault.while_held(everything, |_| Ok::<_, RenameError>(()), cx)
    });
    saved.await?;
    let index = cx.update(|cx| LiveIndex::of(open, cx));
    let notes = index.update(cx, |index, _| index.settled()).await?;
    let moves = Moves::one(from.clone(), to.clone());
    let vault = open.read_with(cx, |open, _| open.vault().clone());
    let plan = cx.background_spawn(async move { notes.plan_moves(&vault, moves) });
    let plan = plan.await?;
    let others = plan.edits().iter().map(|edit| edit.path());
    let others = others.filter(|path| *path != to).cloned();
    let paths = std::iter::once(from.clone()).chain(others).collect();
    let applied = open.update(cx, |vault, cx| {
        vault.while_held(paths, move |vault| plan.apply(vault), cx)
    });
    Ok(applied.await?)
}

/// Takes the last rename back that changed links. The links lead to the old name again, though not
/// always with the same text.
pub fn undo(window: &mut Window, cx: &mut Context<Workspace>) {
    let here = cx.entity_id();
    let last = cx
        .default_global::<Renames>()
        .undo
        .take_if(|(id, _)| *id == here);
    if let Some((_, rename)) = last {
        rename.start(window, cx).detach();
    }
}

#[derive(Clone)]
struct Rename {
    /// What the user moves, without what moves because of it.
    steps: Vec<FileMove>,
    /// The same with the folder notes that go on having the names of their folders.
    moves: Moves,
    is_undo: bool,
}

enum Answer {
    UpdateLinks,
    KeepLinks,
    Cancel,
}

type Handle = WeakEntity<Workspace>;

impl Rename {
    fn start(self, window: &mut Window, cx: &mut Context<Workspace>) -> Task<bool> {
        let failure = match (self.steps.len(), self.is_move()) {
            (1, false) => tr!("The file was not renamed"),
            (1, true) => tr!("The file was not moved"),
            _ => tr!("The files were not moved"),
        };
        if std::mem::replace(&mut cx.default_global::<Renames>().is_running, true) {
            cx.defer_in(window, move |workspace, _, cx| {
                let reason = tr!("another rename is not finished yet");
                workspace.report(failure, &reason, cx);
            });
            return Task::ready(false);
        }
        cx.spawn_in(window, async move |workspace, cx| {
            let result = self.run(&workspace, cx).await;
            if matches!(result, Ok(true)) {
                let (steps, is_undo) = (self.steps.clone(), self.is_undo);
                let tell = |workspace: &mut Workspace, cx: &mut Context<Workspace>| {
                    let here = cx.entity_id();
                    let undo = &mut cx.default_global::<Renames>().undo;
                    undo.take_if(|(id, _)| is_undo && *id == here);
                    workspace.vault().clone().update(cx, |_, cx| {
                        for FileMove { from, to } in steps {
                            OpenVault::tell_renamed(from, to, cx);
                        }
                    });
                };
                workspace.update(cx, tell).ok();
            }
            let finish = |cx: &mut App| cx.default_global::<Renames>().is_running = false;
            AsyncApp::update(cx, finish);
            result.unwrap_or_else(|error| {
                workspace
                    .update(cx, |workspace, cx| workspace.report(failure, &error, cx))
                    .ok();
                false
            })
        })
    }

    /// Says whether the file moved.
    async fn run(&self, workspace: &Handle, cx: &mut AsyncWindowContext) -> Result<bool> {
        let progress = Progress::open(tr!("Looking for links…").as_str(), workspace, cx)?;
        let plan = self.plan(workspace, cx).await;
        let is_cancelled = progress.close(cx);
        if is_cancelled {
            return Ok(false);
        }
        let plan = match plan {
            Ok(plan) => plan,
            Err(error) if error.is::<vault::Error>() => return Err(error),
            Err(error) => {
                return match self.ask_without_links(&error, cx).await? {
                    Answer::Cancel => Ok(false),
                    Answer::UpdateLinks | Answer::KeepLinks => self.move_only(workspace, cx).await,
                };
            }
        };
        if plan.edits().is_empty() && plan.unwritable().is_empty() {
            return self.move_only(workspace, cx).await;
        }
        let answer = match self.is_undo {
            true => Answer::UpdateLinks,
            false => self.ask(&plan, cx).await?,
        };
        match answer {
            Answer::Cancel => Ok(false),
            Answer::KeepLinks => self.move_only(workspace, cx).await,
            Answer::UpdateLinks => {
                let mut result = self.apply(plan, workspace, cx).await;
                let mut tries = 1;
                while tries < MOST_TRIES && result.as_ref().is_err_and(is_unsaved) {
                    tries += 1;
                    let plan = self.plan(workspace, cx).await?;
                    result = self.apply(plan, workspace, cx).await;
                }
                let report = result?;
                let show = |workspace: &mut Workspace, window: &mut Window, cx: &mut Context<_>| {
                    self.show(report, workspace, window, cx);
                };
                workspace.update_in(cx, show).ok();
                Ok(true)
            }
        }
    }

    /// Saves every open note first, because a link that is not on the disk would be missed.
    async fn plan(&self, workspace: &Handle, cx: &mut AsyncWindowContext) -> Result<RenamePlan> {
        save_open_notes(workspace, cx).await?;
        let settled = workspace.update(cx, |workspace, cx| {
            let index = LiveIndex::of(workspace.vault(), cx);
            index.update(cx, |index, _| index.settled())
        })?;
        let notes = settled.await?;
        let moves = self.moves.clone();
        let planned = workspace.update(cx, |workspace, cx| {
            let vault = workspace.vault().read(cx).vault().clone();
            cx.background_spawn(async move { notes.plan_moves(&vault, moves) })
        })?;
        planned.await.map_err(|error| match error {
            RenameError::Vault(error) => error.into(),
            error => error.into(),
        })
    }

    async fn apply(
        &self,
        plan: RenamePlan,
        workspace: &Handle,
        cx: &mut AsyncWindowContext,
    ) -> Result<RenameReport> {
        let edits = plan.edits();
        let progress = Progress::open(tr!("Updating links…").as_str(), workspace, cx)?;
        let on_progress = progress.steps(edits.len(), cx);
        let others = edits.iter().map(|edit| edit.path());
        let has_moved = |path: &VaultPath| self.steps.iter().any(|step| path.is_within(&step.to));
        let others = others.filter(|path| !has_moved(path)).cloned();
        let paths = self.sources().chain(others).collect();
        save_open_notes(workspace, cx).await?;
        let applied = workspace.update(cx, |workspace, cx| {
            workspace.vault().update(cx, |vault, cx| {
                vault.while_held(
                    paths,
                    move |vault| plan.apply_with_progress(vault, on_progress),
                    cx,
                )
            })
        })?;
        let report = applied.await;
        progress.close(cx);
        Ok(report?)
    }

    async fn move_only(&self, workspace: &Handle, cx: &mut AsyncWindowContext) -> Result<bool> {
        let moves = self.moves.clone();
        let moved = workspace.update(cx, |workspace, cx| {
            let vault = workspace.vault().clone();
            let from: Vec<_> = self.sources().collect();
            vault.update(cx, |vault, cx| {
                vault.move_with(&from, move |vault| moves.apply(vault), cx)
            })
        })?;
        moved.await?;
        if self.is_undo {
            workspace
                .update(cx, |workspace, cx| {
                    workspace.show_toast(Toast::new(ToastKind::Success, self.outcome()), cx);
                })
                .ok();
        }
        Ok(true)
    }

    fn sources(&self) -> impl Iterator<Item = VaultPath> {
        self.steps.iter().map(|step| step.from.clone())
    }

    fn is_move(&self) -> bool {
        let mut steps = self.steps.iter();
        steps.any(|step| step.from.parent() != step.to.parent())
    }

    fn only(&self) -> Text {
        match self.is_move() {
            true => tr!("Move Only"),
            false => tr!("Rename Only"),
        }
    }

    /// What is true after it.
    fn outcome(&self) -> String {
        let [FileMove { from, to }] = &*self.steps else {
            return self.outcome_of_several();
        };
        let name = title(from);
        if !self.is_move() {
            return tr!("“{name}” is now “{to}”", to = title(to));
        }
        let folder = to.parent().filter(|folder| !folder.is_root());
        match folder {
            Some(folder) => tr!("“{name}” is now in “{folder}”", folder = folder.name()),
            None => tr!("“{name}” is now at the top of the vault"),
        }
    }

    fn outcome_of_several(&self) -> String {
        let count = self.steps.len();
        if self.is_undo {
            return tr!("{count} items are back where they were");
        }
        let folder = self.steps.first().and_then(|step| step.to.parent());
        match folder.filter(|folder| !folder.is_root()) {
            Some(folder) => tr!(
                "{count} items are now in “{folder}”",
                folder = folder.name()
            ),
            None => tr!("{count} items are now at the top of the vault"),
        }
    }

    async fn ask(&self, plan: &RenamePlan, cx: &mut AsyncWindowContext) -> Result<Answer> {
        let broken = match plan.unwritable().len() {
            0 => String::new(),
            1 => tr!("One link cannot be written for the new name and will lead nowhere.")
                .to_string(),
            count => {
                tr!("{count} links cannot be written for the new name and will lead nowhere.")
            }
        };
        let (alert, answers) = match plan.edits().len() {
            0 => (
                Alert {
                    title: match &*self.steps {
                        [step] => tr!("Links to “{name}” will break", name = title(&step.from)),
                        steps => tr!("Links to {count} items will break", count = steps.len()),
                    }
                    .into(),
                    message: broken.into(),
                    buttons: buttons(&[self.only(), tr!("Cancel")]),
                },
                [Answer::KeepLinks, Answer::Cancel, Answer::Cancel],
            ),
            count => (
                Alert {
                    title: tr!(
                        count,
                        one: "Update links in {count} note?",
                        other: "Update links in {count} notes?"
                    )
                    .into(),
                    message: format!(
                        "{} {broken}",
                        tr!("They will still lead to the right note.")
                    )
                    .trim_end()
                    .to_owned()
                    .into(),
                    buttons: buttons(&[tr!("Update Links"), self.only(), tr!("Cancel")]),
                },
                [Answer::UpdateLinks, Answer::KeepLinks, Answer::Cancel],
            ),
        };
        answer(&alert, answers, cx).await
    }

    async fn ask_without_links(
        &self,
        error: &anyhow::Error,
        cx: &mut AsyncWindowContext,
    ) -> Result<Answer> {
        let title = match &*self.steps {
            [step] => tr!(
                "The links to “{name}” cannot be updated now",
                name = title(&step.from)
            ),
            steps => tr!(
                "The links to {count} items cannot be updated now",
                count = steps.len()
            ),
        };
        let alert = Alert {
            title: title.into(),
            message: format!("{error}.").into(),
            buttons: buttons(&[self.only(), tr!("Cancel")]),
        };
        let answers = [Answer::KeepLinks, Answer::Cancel, Answer::Cancel];
        answer(&alert, answers, cx).await
    }

    fn show(
        &self,
        report: RenameReport,
        workspace: &mut Workspace,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) {
        let left = report::left_links(&report);
        let undo = (!self.is_undo).then(|| {
            let steps = self.steps.iter().rev().map(|step| FileMove {
                from: step.to.clone(),
                to: step.from.clone(),
            });
            let rename = Self {
                steps: steps.collect(),
                moves: self.moves.reversed(),
                is_undo: true,
            };
            cx.default_global::<Renames>().undo = Some((cx.entity_id(), rename));
            undo_action(cx)
        });
        if !left.is_empty() {
            let handle = cx.weak_entity();
            let view = cx.new(|cx| RenameReportView::new(self.outcome(), left, undo, handle, cx));
            workspace.open_modal(
                ModalKind::Dialog,
                tr!("Links that were left"),
                view,
                window,
                cx,
            );
            return;
        }
        let updated = report.updated.len();
        let updated = tr!(
            updated,
            one: "Links in {updated} note are updated",
            other: "Links in {updated} notes are updated"
        );
        let toast = Toast::new(ToastKind::Success, self.outcome()).description(updated);
        let toast = match undo {
            Some(undo) => toast.action(tr!("Undo"), move |window, cx| undo(window, cx)),
            None => toast,
        };
        workspace.show_toast(toast, cx);
    }
}

fn undo_action(cx: &Context<Workspace>) -> Undo {
    let workspace = cx.weak_entity();
    Arc::new(move |window, cx| {
        workspace.update(cx, |_, cx| undo(window, cx)).ok();
    })
}

/// The user typed between the save and the moment when the notes were held. Nothing happened then.
fn is_unsaved(error: &anyhow::Error) -> bool {
    matches!(
        error.downcast_ref::<HeldError<RenameError>>(),
        Some(HeldError::Unsaved(_))
    )
}

/// The first one is for `enter` and the last one for `escape`.
fn buttons(labels: &[Text]) -> Vec<AlertButton> {
    let last = labels.len() - 1;
    let buttons = labels.iter().enumerate().map(|(index, label)| AlertButton {
        label: (*label).into(),
        role: match index {
            0 => ButtonRole::Default,
            index if index == last => ButtonRole::Cancel,
            _ => ButtonRole::Normal,
        },
    });
    buttons.collect()
}

async fn answer(
    alert: &Alert,
    answers: [Answer; 3],
    cx: &mut AsyncWindowContext,
) -> Result<Answer> {
    let chosen = cx.update(|window, cx| show_alert(alert, window, cx))?.await;
    let chosen = chosen.and_then(|index| answers.into_iter().nth(index));
    Ok(chosen.unwrap_or(Answer::Cancel))
}

fn show_resumed(
    workspace: &mut Workspace,
    report: &RenameReport,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    let left = report::left_links(report);
    let outcome = tr!("A rename that was interrupted is finished");
    if left.is_empty() {
        workspace.show_toast(Toast::new(ToastKind::Success, outcome), cx);
        return;
    }
    let handle = cx.weak_entity();
    let view = cx.new(|cx| RenameReportView::new(outcome.to_string(), left, None, handle, cx));
    workspace.open_modal(
        ModalKind::Dialog,
        tr!("Links that were left"),
        view,
        window,
        cx,
    );
}
