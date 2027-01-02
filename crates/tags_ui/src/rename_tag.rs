use anyhow::Result;
use gpui::{AsyncWindowContext, Context, WeakEntity, Window};
use language::tr;
use live_index::LiveIndex;
use note_edit::{EditedNotes, MOST_TRIES, Progress, edit_held_notes, save_open_notes};
use ui::{Toast, ToastKind};
use vault::Vault;
use workspace::{HeldError, Workspace};

use crate::{
    tag_edit::{TagName, rename},
    vault_tags::VaultTags,
};

/// Renames a tag and those below it in every note. `from` is in lower case.
pub fn rename_tag(from: String, to: TagName, window: &mut Window, cx: &mut Context<Workspace>) {
    if from == to.as_str() {
        return;
    }
    cx.spawn_in(window, async move |workspace, cx| {
        let done = run(&from, &to, &workspace, cx).await;
        workspace
            .update(cx, |workspace, cx| match done {
                Ok(outcome) => show(&from, &to, outcome, workspace, cx),
                Err(error) => workspace.report(tr!("The tag was not renamed").as_str(), &error, cx),
            })
            .ok();
    })
    .detach();
}

async fn run(
    from: &str,
    to: &TagName,
    workspace: &WeakEntity<Workspace>,
    cx: &mut AsyncWindowContext,
) -> Result<EditedNotes> {
    let mut tries = 0;
    let outcome = loop {
        tries += 1;
        match write(from, to, workspace, cx).await? {
            Err(HeldError::Unsaved(_)) if tries < MOST_TRIES => {}
            outcome => break outcome?,
        }
    };
    let colors = workspace.update(cx, |workspace, cx| {
        let tags = VaultTags::of(workspace.vault(), cx);
        tags.update(cx, |tags, cx| tags.renamed(from, to, cx))
    })?;
    if let Err(error) = colors.await {
        workspace.update(cx, |workspace, cx| {
            workspace.report(
                tr!("The color of the tag was not kept").as_str(),
                &error,
                cx,
            );
        })?;
    }
    Ok(outcome)
}

/// Nothing is written when the user typed between the save and the moment when the notes are held.
async fn write(
    from: &str,
    to: &TagName,
    workspace: &WeakEntity<Workspace>,
    cx: &mut AsyncWindowContext,
) -> Result<Result<EditedNotes, HeldError<vault::Error>>> {
    save_open_notes(workspace, cx).await?;
    let settled = workspace.update(cx, |workspace, cx| {
        let index = LiveIndex::of(workspace.vault(), cx);
        index.update(cx, |index, _| index.settled())
    })?;
    let notes = settled.await?;
    let notes: Vec<_> = notes.notes_with_tag(from).into_iter().cloned().collect();
    let progress = Progress::open(tr!("Renaming the tag…").as_str(), workspace, cx)?;
    let on_progress = progress.steps(notes.len(), cx);
    let (from, to) = (from.to_owned(), to.clone());
    let written = workspace.update(cx, |workspace, cx| {
        workspace.vault().update(cx, |vault, cx| {
            let held = notes.clone();
            let action = move |vault: &Vault| {
                let plan = |text: &str| rename(text, &from, &to);
                Ok(edit_held_notes(vault, &notes, plan, on_progress))
            };
            vault.while_held(held, action, cx)
        })
    })?;
    let written = written.await;
    progress.close(cx);
    Ok(written)
}

fn show(
    from: &str,
    to: &TagName,
    outcome: EditedNotes,
    workspace: &mut Workspace,
    cx: &mut Context<Workspace>,
) {
    let failed = outcome.failed.len();
    if let Some(note) = outcome.failed.first() {
        let failure = tr!(
            failed,
            one: "#{from} is still in {failed} note",
            other: "#{from} is still in {failed} notes"
        );
        let reason = match failed {
            1 => tr!("“{note}” could not be changed"),
            _ => tr!("“{note}” and others could not be changed"),
        };
        workspace.report(&failure, &reason, cx);
        return;
    }
    let toast = Toast::new(ToastKind::Success, tr!("#{from} is now {to}"));
    let changed = outcome.changed;
    let toast = toast.description(tr!(
        changed,
        one: "Changed in {changed} note",
        other: "Changed in {changed} notes"
    ));
    workspace.show_toast(toast, cx);
}

pub(crate) fn count(notes: usize) -> String {
    tr!(notes, one: "{notes} note", other: "{notes} notes")
}
