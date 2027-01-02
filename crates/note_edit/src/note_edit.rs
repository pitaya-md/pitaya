//! Changes to notes that do not come from typing: a task that is done, a tag, a property, or links
//! in many notes at once. The text that a user has not saved yet is never lost.

mod progress;

use language::tr;
use std::{
    fmt,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

use gpui::{AppContext, AsyncApp, AsyncWindowContext, Entity, WeakEntity};
use markdown::Patch;
use notes_index::in_parallel;
use vault::{Vault, VaultPath, VersionReason};
use workspace::{Flushed, OpenVault, Workspace};

pub use progress::Progress;

language::translations!();

/// How often to try again when the user or another program changes a note at the same time.
pub const MOST_TRIES: usize = 5;

#[derive(Debug, thiserror::Error)]
pub enum EditError<E: fmt::Display + fmt::Debug> {
    #[error(transparent)]
    Vault(#[from] Arc<vault::Error>),
    #[error(
        "{}",
        tr!("{note} changed at the same time. Open it to choose which text to keep", note = .0)
    )]
    Unsaved(VaultPath),
    /// The text of the note does not allow the change.
    #[error("{0}")]
    Refused(E),
}

/// Changes a note and saves it. A note that is open changes in its editor, where the user can undo
/// it. The text that it had stays as a version. `plan` runs in the background, and again when the
/// text changed meanwhile.
pub async fn edit_note<R: Send + 'static, E: fmt::Display + fmt::Debug + Send + 'static>(
    vault: &Entity<OpenVault>,
    note: &VaultPath,
    plan: impl Fn(&str) -> Result<(Patch, R), E> + Send + Sync + 'static,
    cx: &mut AsyncApp,
) -> Result<R, EditError<E>> {
    let document = vault
        .update(cx, |vault, cx| vault.open_document(note, cx))
        .await?;
    let plan = Arc::new(plan);
    let mut tries = 0;
    let result = loop {
        let read = document.read_with(cx, |document, cx| document.buffer().read(cx).snapshot());
        let (plan, version) = (plan.clone(), read.version());
        let planned = cx.background_spawn(async move {
            let text = read.to_string();
            plan(&text).map(|(patch, result)| (text, patch, result))
        });
        let (text, patch, result) = planned.await.map_err(EditError::Refused)?;
        if !patch.is_empty() {
            let (path, is_read_only) = document.read_with(cx, |document, _| {
                (document.path().clone(), document.is_read_only())
            });
            if is_read_only {
                return Err(Arc::new(vault::Error::ReadOnly(note.clone())).into());
            }
            let vault = vault.read_with(cx, |vault, _| vault.vault().clone());
            let kept = cx.background_spawn(async move {
                vault.keep_version(&path, &text, VersionReason::External)
            });
            if let Err(error) = kept.await {
                log::warn!("no version of {note} was kept: {error}");
            }
        }
        let is_edited = document.update(cx, |document, cx| {
            document.buffer().clone().update(cx, |buffer, cx| {
                let edits = patch.replacements().iter();
                let edits = edits.map(|edit| (edit.range.clone(), edit.text.as_str()));
                buffer.snapshot().version() == version && buffer.edit(edits, cx).is_ok()
            })
        });
        if is_edited {
            break result;
        }
        tries += 1;
        if tries == MOST_TRIES {
            return Err(EditError::Unsaved(note.clone()));
        }
    };
    let flushed = document.update(cx, |document, cx| document.flush(cx)).await;
    match flushed {
        Flushed::Saved => Ok(result),
        Flushed::Drafted | Flushed::Held | Flushed::Unsaved => {
            Err(EditError::Unsaved(note.clone()))
        }
    }
}

/// What [`edit_held_notes`] did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EditedNotes {
    /// How many notes have another text now.
    pub changed: usize,
    pub failed: Vec<VaultPath>,
}

/// Changes many notes on the disk, inside of [`OpenVault::while_held`]. `on_progress` learns after
/// each note how many are done.
pub fn edit_held_notes<E: Into<anyhow::Error>>(
    vault: &Vault,
    notes: &[VaultPath],
    plan: impl Fn(&str) -> Result<Patch, E> + Sync,
    on_progress: impl Fn(usize) + Sync,
) -> EditedNotes {
    let count = AtomicUsize::new(0);
    let edited = in_parallel(notes, |note| {
        let edited = edit_file(vault, note, &plan);
        on_progress(count.fetch_add(1, Ordering::Relaxed) + 1);
        edited
    });
    let mut outcome = EditedNotes::default();
    for (note, edited) in notes.iter().zip(edited) {
        match edited {
            Ok(has_changed) => outcome.changed += usize::from(has_changed),
            Err(error) => {
                log::warn!("{note} was not changed: {error}");
                outcome.failed.push(note.clone());
            }
        }
    }
    outcome
}

fn edit_file<E: Into<anyhow::Error>>(
    vault: &Vault,
    note: &VaultPath,
    plan: &impl Fn(&str) -> Result<Patch, E>,
) -> anyhow::Result<bool> {
    let mut tries = 0;
    loop {
        tries += 1;
        let read = vault.read(note)?;
        let patch = plan(&read.text).map_err(Into::into)?;
        if patch.is_empty() {
            return Ok(false);
        }
        match vault.edit(note, read.revision, &patch.apply(&read.text)) {
            Err(vault::Error::Conflict { .. }) if tries < MOST_TRIES => {}
            written => {
                written?;
                return Ok(true);
            }
        }
    }
}

/// Saves every open note, before a change of many notes. Tries again while the user types on,
/// because a note is then unsaved without a reason to stop.
pub async fn save_open_notes(
    workspace: &WeakEntity<Workspace>,
    cx: &mut AsyncWindowContext,
) -> anyhow::Result<()> {
    let mut tries = 0;
    loop {
        tries += 1;
        let saved = workspace.update(cx, |workspace, cx| {
            workspace.vault().update(cx, |vault, cx| {
                let everything = vec![VaultPath::root()];
                vault.while_held(everything, |_| Ok::<_, vault::Error>(()), cx)
            })
        })?;
        let Err(error) = saved.await else {
            return Ok(());
        };
        let has_problem = workspace.update(cx, |workspace, cx| {
            let mut unsaved = workspace.vault().read(cx).unsaved_documents(cx);
            unsaved.any(|document| document.read(cx).problem().is_some())
        })?;
        if has_problem || tries == MOST_TRIES {
            return Err(error.into());
        }
    }
}
