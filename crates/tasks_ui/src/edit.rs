use date_picker::today;
use gpui::{App, AppContext, AsyncApp, Entity, SharedString, WeakEntity};
use language::tr;
use live_index::LiveIndex;
use note_edit::{EditError, edit_note};
use notes_index::{INBOX, Schedule};
use tasks::{ChangeError, TaskChange, TaskEdit, TaskItem, relative_day, with_task, write_file};
use ui::{Toast, ToastKind};
use vault::VaultPath;
use workspace::{OpenVault, Workspace};

#[derive(Debug, thiserror::Error)]
pub enum TaskError {
    #[error(
        "{}",
        tr!("{note} changed at the same time. Open it to choose which text to keep", note = .0)
    )]
    Unsaved(VaultPath),
    #[error("{}", tr!("the vault is closed"))]
    Closed,
    #[error(transparent)]
    Change(#[from] ChangeError),
}

impl From<EditError<ChangeError>> for TaskError {
    fn from(error: EditError<ChangeError>) -> Self {
        match error {
            EditError::Vault(error) => Self::Change(error.into()),
            EditError::Unsaved(note) => Self::Unsaved(note),
            EditError::Refused(error) => Self::Change(error),
        }
    }
}

/// Changes a task in its note. An open note changes in its editor, where the user can undo it.
pub async fn change_task(
    vault: &Entity<OpenVault>,
    task: TaskItem,
    change: TaskChange,
    cx: &mut AsyncApp,
) -> Result<Option<TaskEdit>, TaskError> {
    if task.is_in_inbox() {
        return change_inbox(
            vault,
            move |text| {
                let planned = change.plan(text, &task);
                let gone = || ChangeError::Gone(task.key.note.clone());
                let (patch, edit) = planned.ok_or_else(gone)?;
                Ok((patch.apply(text), edit))
            },
            cx,
        )
        .await;
    }
    let note = task.key.note.clone();
    let plan = move |text: &str| {
        let planned = change.plan(text, &task);
        planned.ok_or_else(|| ChangeError::Gone(task.key.note.clone()))
    };
    Ok(edit_note(vault, &note, plan, cx).await?)
}

/// Changes the inbox, which no editor shows.
async fn change_inbox<R: Send + 'static>(
    vault: &Entity<OpenVault>,
    change: impl Fn(&str) -> Result<(String, R), ChangeError> + Send + 'static,
    cx: &mut AsyncApp,
) -> Result<R, TaskError> {
    let files = vault.read_with(cx, |vault, _| vault.vault().clone());
    let changed = cx
        .background_spawn(async move {
            let inbox = VaultPath::parse(INBOX).map_err(|_| TaskError::Closed)?;
            Ok::<_, TaskError>(write_file(&files, &inbox, change)?)
        })
        .await?;
    cx.update(|cx| {
        LiveIndex::of(vault, cx).update(cx, |index, _| index.inbox_changed());
    });
    Ok(changed)
}

/// Adds a task at the end of the inbox.
pub async fn add_task(
    vault: &Entity<OpenVault>,
    title: String,
    schedule: Schedule,
    cx: &mut AsyncApp,
) -> Result<(), TaskError> {
    change_inbox(
        vault,
        move |text| Ok((with_task(text, &title, &schedule), ())),
        cx,
    )
    .await
}

/// Completes a task or opens it again, and offers to undo that.
pub fn toggle(
    task: &TaskItem,
    vault: &Entity<OpenVault>,
    workspace: &WeakEntity<Workspace>,
    cx: &mut App,
) {
    if let Some(today) = today() {
        let change = TaskChange::Toggle(today);
        run(task.clone(), change, vault, workspace.clone(), cx);
    }
}

/// Changes a task and tells the user when that fails.
pub fn run(
    task: TaskItem,
    change: TaskChange,
    vault: &Entity<OpenVault>,
    workspace: WeakEntity<Workspace>,
    cx: &mut App,
) {
    let vault = vault.clone();
    let was_toggled = matches!(change, TaskChange::Toggle(_)) && !task.is_done;
    cx.spawn(async move |cx| {
        let changed = change_task(&vault, task, change, cx).await;
        let shown = workspace.update(cx, |workspace, cx| match changed {
            Ok(Some(edit)) if was_toggled => {
                let toast = Toast::new(ToastKind::Success, outcome(&edit));
                let handle = cx.weak_entity();
                let toast = toast.action(tr!("Undo"), move |_, cx| {
                    let change = TaskChange::Restore(edit.before.clone());
                    run(edit.task.clone(), change, &vault, handle.clone(), cx);
                });
                workspace.show_toast(toast, cx);
            }
            Ok(_) => {}
            Err(error) => workspace.report(tr!("The task was not changed"), &error, cx),
        });
        if shown.is_err() {
            log::info!("the window closed before a task was changed");
        }
    })
    .detach();
}

fn outcome(edit: &TaskEdit) -> SharedString {
    let title = edit.task.title();
    match edit.next_due.zip(today()) {
        Some((next, today)) => tr!(
            "“{title}” done, next {day}",
            day = relative_day(next, today)
        ),
        None => tr!("“{title}” done"),
    }
    .into()
}
