use std::{
    cell::RefCell,
    mem,
    ops::Range,
    path::Path,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

use editor::{
    Bias, Buffer, BufferEvent, ChangeSet, EditError, Origin, Snapshot, Transaction, Version,
};
use futures::channel::oneshot;
use gpui::{App, AppContext, Context, Entity, EventEmitter, Subscription, Task};
use jiff::Timestamp;
use merge::{Merge, merge_markdown, text_edits};
use properties::{NoteEvent, NoteStamps};
use vault::{Error, Note, OutsideFile, Revision, Saved, VaultPath};

use crate::{
    held_texts::HeldTexts,
    storage::{DraftId, Storage},
};

/// How long typing has to pause before the text is saved.
pub const SAVE_DELAY: Duration = Duration::from_millis(400);
/// How long text stays unsaved at most while the user keeps typing.
pub const LONGEST_SAVE_DELAY: Duration = Duration::from_secs(5);
/// How long to wait before a failed save is tried again.
pub const RETRY_DELAY: Duration = Duration::from_secs(5);
/// How long a file outside of the vault has to stay as it is before it is read, so that another
/// program can finish writing it.
const QUIET: Duration = Duration::from_millis(50);

/// The stamps of a vault, as every open note of it sees them.
pub(crate) type SharedStamps = Rc<RefCell<NoteStamps>>;

/// An open note: its text, and what is known about its file.
///
/// Every step that touches the file runs in one worker, one after the other. The rest of the app
/// only asks for a step and reads the outcome.
pub struct Document {
    storage: Storage,
    path: VaultPath,
    buffer: Entity<Buffer>,
    file: FileVersion,
    problem: Option<Problem>,
    /// Whether the vault refuses changes to this note.
    is_read_only: bool,
    /// Text of the user that the note could not take, because it is read-only now.
    has_set_text_aside: bool,
    draft: Option<Draft>,
    copy: Option<SavedCopy>,
    stamps: SharedStamps,
    stamped: Option<Stamped>,
    /// Whether another computer writes who edited the text and when.
    leaves_stamps: bool,
    /// Whether the person here changed the text since the last stamp.
    has_own_edits: bool,
    requests: Requests,
    autosave: Option<Autosave>,
    worker: Option<Task<()>>,
    holds: usize,
    waiting_for_pause: Vec<oneshot::Sender<()>>,
    waiting_for_idle: Vec<oneshot::Sender<()>>,
    /// Hears of changes of a file that is in no vault.
    _following: Option<Task<()>>,
    _edits: Subscription,
}

/// The content of the file, as far as this document has read or written it.
#[derive(Clone, Debug)]
struct FileVersion {
    /// `None` when the next save has to create the file.
    revision: Option<Revision>,
    /// The version of the buffer with the same text, if it ever had it.
    version: Option<Version>,
    /// The text of the file, which changes on both sides are merged from. `None` when the user
    /// chose to write over the file.
    text: Option<Snapshot>,
}

impl FileVersion {
    /// The file has the text that the buffer had at this version.
    fn same_as(text: Snapshot, revision: Revision) -> Self {
        Self {
            revision: Some(revision),
            version: Some(text.version()),
            text: Some(text),
        }
    }

    /// The next save writes over the file.
    fn overwritten(revision: Option<Revision>) -> Self {
        Self {
            revision,
            version: None,
            text: None,
        }
    }
}

/// Why the text and the file differ without a save on its way.
#[derive(Clone, Debug)]
pub enum Problem {
    /// The last step failed. Saving is tried again.
    Failed(Arc<Error>),
    /// Another program changed the same lines of the file as the user, whose text is not saved. The
    /// user has to choose.
    Changed(Arc<Note>),
    /// Another program deleted the file.
    Deleted,
}

/// An open file that is in no vault.
pub struct OutsideDocument {
    pub document: Entity<Document>,
    /// New files next to it, with texts that could not be saved the last time.
    pub copies: Vec<Saved>,
}

struct Draft {
    id: DraftId,
    version: Version,
}

/// The note that keeps the text of the editor when the user wants both versions.
struct SavedCopy {
    saved: Saved,
    version: Version,
}

/// The text after the app wrote into it who edited it and when.
struct Stamped {
    text: Snapshot,
    /// Takes the stamp back.
    inverse: ChangeSet,
}

struct Autosave {
    deadline: Instant,
    _timer: Task<()>,
}

#[derive(Default)]
struct Requests {
    read: Option<Reload>,
    copy: bool,
    write: bool,
    draft: bool,
}

/// What a read does with text that is not saved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reload {
    /// `seen` is the revision that a change of the file announced.
    Compare {
        seen: Option<Revision>,
    },
    Replace,
}

/// Where the text of a document is after a [`Document::flush`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flushed {
    Saved,
    /// The note could not be saved, and a draft in `.pitaya/recovered` holds the text.
    Drafted,
    /// The vault took neither the note nor a draft. The app holds the text until it opens the vault
    /// again.
    Held,
    Unsaved,
}

enum Step {
    Read {
        path: VaultPath,
        reload: Reload,
        base: Snapshot,
        ancestor: Option<Snapshot>,
        /// What the file held when this document last read or wrote it.
        known: Option<(Revision, Snapshot)>,
    },
    Copy {
        path: VaultPath,
        previous: Option<Saved>,
        text: Snapshot,
    },
    Write {
        path: VaultPath,
        revision: Option<Revision>,
        text: Snapshot,
    },
    KeepDraft {
        path: VaultPath,
        previous: Option<DraftId>,
        base: Option<Revision>,
        text: Snapshot,
    },
    DropDraft(DraftId),
}

/// The file, next to the text that the buffer had when it was read.
struct ReadNote {
    note: Note,
    /// Lead from the text to the file.
    edits: Vec<(Range<usize>, String)>,
    /// `None` when both have changed the same lines, or when the text had no changes of its own.
    merged: Option<MergedText>,
}

struct MergedText {
    /// Lead from the text to one that has the changes of the file too.
    edits: Vec<(Range<usize>, String)>,
    file: Snapshot,
}

enum Outcome {
    Read {
        reload: Reload,
        base: Version,
        result: Result<ReadNote, Error>,
    },
    Copied {
        version: Version,
        result: Result<Saved, Error>,
    },
    Written {
        path: VaultPath,
        text: Snapshot,
        result: Result<Saved, Error>,
    },
    Drafted {
        version: Version,
        result: Result<DraftId, Error>,
    },
    DraftDropped(Result<(), Error>),
}

#[derive(Clone, Debug)]
pub enum DocumentEvent {
    /// The user kept both versions, and this is the new note with the text from the editor.
    CopySaved(VaultPath),
    CopyFailed(Arc<Error>),
}

impl EventEmitter<DocumentEvent> for Document {}

impl Document {
    /// Reads a note. The returned function makes the document on the main thread.
    pub(crate) fn load(
        storage: &Storage,
        path: &VaultPath,
    ) -> Result<impl FnOnce(SharedStamps, &mut App) -> Entity<Self> + Send + use<>, Error> {
        let note = storage.read(path)?;
        let buffer = Buffer::new(&note.text);
        let storage = storage.clone();
        Ok(move |stamps: SharedStamps, cx: &mut App| {
            let buffer = cx.new(|_| buffer);
            cx.new(|cx| Self::new(storage, stamps, note.path, note.revision, buffer, cx))
        })
    }

    fn new(
        storage: Storage,
        stamps: SharedStamps,
        path: VaultPath,
        revision: Revision,
        buffer: Entity<Buffer>,
        cx: &mut Context<Self>,
    ) -> Self {
        let edits = cx.subscribe(&buffer, |this, _, event, cx| {
            let BufferEvent::Edited(transaction) = event;
            this.edited(transaction, cx);
        });
        let file = FileVersion::same_as(buffer.read(cx).snapshot(), revision);
        let is_read_only = !storage.may_write(&path);
        buffer.update(cx, |buffer, _| buffer.set_read_only(is_read_only));
        Self {
            storage,
            path,
            buffer,
            file,
            problem: None,
            is_read_only,
            has_set_text_aside: false,
            draft: None,
            copy: None,
            stamps,
            stamped: None,
            leaves_stamps: false,
            has_own_edits: false,
            requests: Requests::default(),
            autosave: None,
            worker: None,
            holds: 0,
            waiting_for_pause: Vec::new(),
            waiting_for_idle: Vec::new(),
            _following: None,
            _edits: edits,
        }
    }

    /// Reads a file that is in no vault, with the texts that `held` kept for it. The app adds nothing
    /// to its text, and follows what other programs do to it.
    pub(crate) fn load_outside(
        file: OutsideFile,
        held: Option<HeldTexts>,
    ) -> Result<impl FnOnce(&mut App) -> OutsideDocument + Send + use<>, Error> {
        let copies = held.as_ref().map(|held| held.give_back_to_file(&file));
        let watch = file.watch();
        let watch =
            watch.inspect_err(|error| log::warn!("{} is not followed: {error}", file.name()));
        let name = file.name().clone();
        let make = Self::load(&Storage::of_file(file, held), &name)?;
        Ok(move |cx: &mut App| {
            let document = make(SharedStamps::default(), cx);
            document.update(cx, |document, cx| {
                document.leaves_stamps = true;
                document._following = watch.ok().map(|(watcher, changes)| {
                    cx.spawn(async move |this, cx| {
                        let _watcher = watcher;
                        while changes.recv().await.is_ok() {
                            cx.background_executor().timer(QUIET).await;
                            changes.try_recv().ok();
                            if this.update(cx, Self::check_file).is_err() {
                                break;
                            }
                        }
                    })
                });
            });
            OutsideDocument {
                document,
                copies: copies.unwrap_or_default(),
            }
        })
    }

    /// Where the file is when it is in no vault. [`Self::path`] is only its name then.
    pub fn outside(&self) -> Option<&Path> {
        self.storage.outside()
    }

    pub fn path(&self) -> &VaultPath {
        &self.path
    }

    pub fn buffer(&self) -> &Entity<Buffer> {
        &self.buffer
    }

    pub fn problem(&self) -> Option<&Problem> {
        self.problem.as_ref()
    }

    /// Whether the user may see the note but not change it.
    pub fn is_read_only(&self) -> bool {
        self.is_read_only
    }

    /// Whether text of the user is among the recovered ones, because the note became read-only
    /// before that was saved.
    pub fn has_set_text_aside(&self) -> bool {
        self.has_set_text_aside
    }

    /// Asks the vault again whether the note may change. Text that can no longer be saved goes to
    /// the recovered ones, and the note shows what its file holds.
    pub(crate) fn follow_permission(&mut self, cx: &mut Context<Self>) {
        let is_read_only = !self.storage.may_write(&self.path);
        if self.is_read_only == is_read_only {
            return;
        }
        self.is_read_only = is_read_only;
        self.buffer
            .update(cx, |buffer, _| buffer.set_read_only(is_read_only));
        cx.notify();
        if self.is_unsaved(cx) {
            self.save(cx);
        }
    }

    /// The newest content of the file that the text has all of.
    pub fn file_revision(&self) -> Option<Revision> {
        self.file.revision
    }

    pub fn is_unsaved(&self, cx: &App) -> bool {
        self.file.version != Some(self.text(cx).version())
    }

    fn text(&self, cx: &App) -> Snapshot {
        self.buffer.read(cx).snapshot()
    }

    /// Applies what someone else changed in the same note. A person who may only read sees it too,
    /// and nobody has to save it for them.
    pub fn receive(&mut self, changes: ChangeSet, cx: &mut Context<Self>) -> Result<(), EditError> {
        self.buffer
            .update(cx, |buffer, cx| buffer.receive(changes, cx))
    }

    /// While several people edit the note, only one computer writes into it who edited it and when.
    /// Two of them would do it at the same place at once, and get both texts.
    pub fn leave_stamps(&mut self, leaves_stamps: bool) {
        self.leaves_stamps = leaves_stamps;
    }

    fn edited(&mut self, edit: &Transaction, cx: &mut Context<Self>) {
        let before = edit.before.version();
        let is_stamp = |stamped: &Stamped| stamped.text.version() == edit.after.version();
        self.has_own_edits |=
            edit.origin != Origin::Others && !self.stamped.as_ref().is_some_and(is_stamp);
        if self.is_read_only && edit.origin == Origin::Others && self.file.version == Some(before) {
            self.file.version = Some(edit.after.version());
        }
        if self.file.version == Some(before) || !self.is_unsaved(cx) {
            cx.notify();
        }
        self.schedule_save(SAVE_DELAY, cx);
    }

    fn schedule_save(&mut self, delay: Duration, cx: &mut Context<Self>) {
        let executor = cx.background_executor().clone();
        let now = executor.now();
        let deadline = self
            .autosave
            .as_ref()
            .map_or(now + LONGEST_SAVE_DELAY, |autosave| autosave.deadline);
        let delay = delay.min(deadline.saturating_duration_since(now));
        let timer = cx.spawn(async move |this, cx| {
            executor.timer(delay).await;
            this.update(cx, |this, cx| {
                this.autosave = None;
                this.save(cx);
            })
            .ok();
        });
        self.autosave = Some(Autosave {
            deadline,
            _timer: timer,
        });
    }

    /// Saves unsaved text without waiting for a pause in typing.
    pub fn save(&mut self, cx: &mut Context<Self>) {
        self.requests.write = true;
        self.work(cx);
    }

    /// Saves the whole text, and tells where it is after that.
    pub fn flush(&mut self, cx: &mut Context<Self>) -> Task<Flushed> {
        self.save(cx);
        if self.is_idle() {
            return Task::ready(self.flushed(cx));
        }
        let (sender, idle) = oneshot::channel();
        self.waiting_for_idle.push(sender);
        cx.spawn(async move |this, cx| {
            if idle.await.is_err() {
                return Flushed::Unsaved;
            }
            this.read_with(cx, |this, cx| this.flushed(cx))
                .unwrap_or(Flushed::Unsaved)
        })
    }

    fn flushed(&self, cx: &App) -> Flushed {
        if !self.is_unsaved(cx) {
            return Flushed::Saved;
        }
        let version = self.text(cx).version();
        match &self.draft {
            Some(draft) if draft.version == version => match draft.id {
                DraftId::Recovered(_) => Flushed::Drafted,
                DraftId::Held(_) => Flushed::Held,
            },
            _ => Flushed::Unsaved,
        }
    }

    fn is_drafted(&self, version: Version) -> bool {
        self.draft
            .as_ref()
            .is_some_and(|draft| draft.version == version)
    }

    /// Compares the text with the file, because another program may have changed that.
    pub(crate) fn check_file(&mut self, cx: &mut Context<Self>) {
        if self.requests.read != Some(Reload::Replace) {
            self.requests.read = Some(Reload::Compare { seen: None });
        }
        self.work(cx);
    }

    /// Takes note of a change of the file. The change may be a save of this document whose outcome
    /// is not known yet.
    pub(crate) fn file_changed(&mut self, revision: Option<Revision>, cx: &mut Context<Self>) {
        if matches!(
            self.requests.read,
            None | Some(Reload::Compare { seen: Some(_) })
        ) {
            self.requests.read = Some(Reload::Compare { seen: revision });
        }
        self.work(cx);
    }

    /// Writes the text over the version that the problem is about. When the file has changed yet
    /// again, that is a new conflict.
    pub fn keep_text(&mut self, cx: &mut Context<Self>) {
        match self.problem.take() {
            Some(Problem::Changed(note)) => {
                self.file = FileVersion::overwritten(Some(note.revision));
            }
            Some(Problem::Deleted) => self.file = FileVersion::overwritten(None),
            other => self.problem = other,
        }
        cx.notify();
        self.save(cx);
    }

    /// Replaces the text by what the file holds, as an edit that can be undone.
    pub fn use_file(&mut self, cx: &mut Context<Self>) {
        self.requests.read = Some(Reload::Replace);
        self.work(cx);
    }

    /// Saves the text as a new note next to this one, then replaces it by what the file holds.
    pub fn keep_both(&mut self, cx: &mut Context<Self>) {
        self.requests.copy = true;
        self.work(cx);
    }

    /// Lets the running step finish and starts no other until [`Self::release`]. For the time in
    /// which the file moves.
    pub(crate) fn hold(&mut self) -> oneshot::Receiver<()> {
        self.holds += 1;
        let (sender, paused) = oneshot::channel();
        self.waiting_for_pause.push(sender);
        if self.worker.is_none() {
            self.wake_paused();
        }
        paused
    }

    pub(crate) fn release(&mut self, cx: &mut Context<Self>) {
        self.holds -= 1;
        self.work(cx);
    }

    pub(crate) fn moved_to(&mut self, path: VaultPath, cx: &mut Context<Self>) {
        self.path = path;
        self.follow_permission(cx);
        cx.notify();
        if self.problem.is_some() {
            self.check_file(cx);
        }
    }

    fn is_idle(&self) -> bool {
        self.worker.is_none() && self.holds == 0
    }

    fn wake_paused(&mut self) {
        for waiting in mem::take(&mut self.waiting_for_pause) {
            waiting.send(()).ok();
        }
    }

    fn work(&mut self, cx: &mut Context<Self>) {
        if self.worker.is_some() {
            return;
        }
        if self.holds > 0 {
            self.wake_paused();
            return;
        }
        if self.requests.write && self.requests.read.is_none() && !self.requests.copy {
            self.stamp(cx);
        }
        let Some(step) = self.next_step(cx) else {
            for waiting in mem::take(&mut self.waiting_for_idle) {
                waiting.send(()).ok();
            }
            return;
        };
        let storage = self.storage.clone();
        let outcome = cx.background_spawn(async move { step.run(&storage) });
        self.worker = Some(cx.spawn(async move |this, cx| {
            let outcome = outcome.await;
            this.update(cx, |this, cx| {
                this.worker = None;
                this.finish(outcome, cx);
                cx.notify();
                this.work(cx);
            })
            .ok();
        }));
    }

    /// Writes into the unsaved text who edited it and when, where the note has these properties. The
    /// text of a file that another program changed is not unsaved, so it stays as it is.
    fn stamp(&mut self, cx: &mut Context<Self>) {
        let text = self.text(cx);
        let stamped = self.stamped.as_ref().map(|stamped| stamped.text.version());
        let is_new = self.is_unsaved(cx) && stamped != Some(text.version());
        if !is_new
            || self.leaves_stamps
            || self.is_read_only
            || self.must_choose()
            || !self.path.is_markdown()
        {
            return;
        }
        let now = Timestamp::now().into();
        let source = text.to_string();
        let mut stamps = self.stamps.borrow().clone();
        stamps.author = stamps.author.filter(|_| self.has_own_edits);
        self.has_own_edits = false;
        let patch = stamps.patch(NoteEvent::Saved, &source, &now);
        let edits = match &patch {
            Ok(patch) => patch.replacements().iter(),
            Err(error) => {
                log::debug!("{} keeps its last edit time: {error}", self.path);
                return;
            }
        };
        let edits = edits.map(|edit| (edit.range.clone(), edit.text.as_str()));
        self.stamped = self.amend(&text, edits, cx);
    }

    /// Takes the stamp back that `unsaved` has, because its file has changed. The file may have a
    /// stamp of its own, and the next save makes a new one. What the user changed since stays.
    fn take_stamp_back(&mut self, unsaved: Version, cx: &mut Context<Self>) {
        let stamped = self.stamped.take();
        let Some(Stamped { text, inverse }) =
            stamped.filter(|stamped| stamped.text.version() == unsaved)
        else {
            return;
        };
        let since = self.buffer.read(cx).changes_since(&text);
        let edits = inverse.edits().iter().filter_map(|edit| {
            let start = since.map_offset(edit.range.start, Bias::Right);
            let end = since.map_offset(edit.range.end, Bias::Left);
            let is_whole = end.checked_sub(start) == Some(edit.range.len());
            is_whole.then(|| (start..end, edit.text.clone()))
        });
        let current = self.text(cx);
        self.amend(&current, edits, cx);
    }

    fn amend<T: Into<Arc<str>>>(
        &self,
        text: &Snapshot,
        edits: impl IntoIterator<Item = (Range<usize>, T)>,
        cx: &mut Context<Self>,
    ) -> Option<Stamped> {
        let amended = ChangeSet::new(text, edits).and_then(|changes| {
            let inverse = changes.invert(text);
            self.buffer.update(cx, |buffer, cx| {
                buffer.amend(changes, cx)?;
                Ok(Stamped {
                    text: buffer.snapshot(),
                    inverse,
                })
            })
        });
        amended
            .inspect_err(|error| log::error!("{} was not stamped: {error}", self.path))
            .ok()
    }

    fn next_step(&mut self, cx: &App) -> Option<Step> {
        let must_choose = self.must_choose();
        let text = self.buffer.read(cx).snapshot();
        let is_drafted = self.is_drafted(text.version());
        let requests = &mut self.requests;
        let path = self.path.clone();
        let is_unsaved = self.file.version != Some(text.version());
        requests.copy &= is_unsaved;
        if requests.copy {
            let copy = self.copy.as_ref();
            if copy.is_none_or(|copy| copy.version != text.version()) {
                return Some(Step::Copy {
                    path,
                    previous: copy.map(|copy| copy.saved.clone()),
                    text,
                });
            }
            requests.read = Some(Reload::Replace);
        }
        if let Some(Reload::Compare { seen: Some(seen) }) = requests.read
            && self.file.revision == Some(seen)
            && self.problem.is_none()
        {
            requests.read = None;
        }
        if let Some(reload) = requests.read.take() {
            return Some(Step::Read {
                // Lines do not merge into valid text in other formats, such as JSON.
                ancestor: self
                    .file
                    .text
                    .clone()
                    .filter(|_| is_unsaved && path.is_markdown()),
                known: self.file.revision.zip(self.file.text.clone()),
                path,
                reload,
                base: text,
            });
        }
        if !is_unsaved {
            (requests.write, requests.draft) = (false, false);
            return self.draft.take().map(|draft| Step::DropDraft(draft.id));
        }
        let wants_write = mem::take(&mut requests.write);
        let wants_draft = mem::take(&mut requests.draft) || wants_write;
        let is_deleted = matches!(self.problem, Some(Problem::Deleted));
        if wants_write && is_drafted && self.is_read_only && !is_deleted {
            return Some(Step::Read {
                path,
                reload: Reload::Replace,
                base: text,
                ancestor: None,
                known: None,
            });
        }
        if wants_write && !is_drafted && matches!(self.problem, Some(Problem::Changed(_))) {
            // What the user typed since may have ended the conflict.
            requests.draft = true;
            return Some(Step::Read {
                ancestor: self.file.text.clone().filter(|_| path.is_markdown()),
                known: None,
                path,
                reload: Reload::Compare { seen: None },
                base: text,
            });
        }
        if wants_write && !must_choose && !self.is_read_only {
            return Some(Step::Write {
                path,
                revision: self.file.revision,
                text,
            });
        }
        if wants_draft && !is_drafted {
            return Some(Step::KeepDraft {
                path,
                previous: self.draft.as_ref().map(|draft| draft.id.clone()),
                base: self.file.revision.filter(|_| !must_choose),
                text,
            });
        }
        None
    }

    fn finish(&mut self, outcome: Outcome, cx: &mut Context<Self>) {
        match outcome {
            Outcome::Read {
                reload,
                base,
                result,
            } => self.finish_read(reload, base, result, cx),
            Outcome::Copied { version, result } => match result {
                Ok(saved) => self.copy = Some(SavedCopy { saved, version }),
                Err(error) => {
                    log::error!("could not save a copy of {}: {error}", self.path);
                    self.requests.copy = false;
                    self.requests.draft = true;
                    cx.emit(DocumentEvent::CopyFailed(Arc::new(error)));
                }
            },
            Outcome::Written { path, text, result } => self.finish_write(path, text, result, cx),
            Outcome::Drafted { version, result } => match result {
                Ok(id) => {
                    self.draft = Some(Draft { id, version });
                    self.requests.write |= self.is_read_only;
                }
                Err(error) => log::error!("could not keep a draft of {}: {error}", self.path),
            },
            Outcome::DraftDropped(result) => {
                if let Err(error) = result {
                    log::warn!("could not remove a draft of {}: {error}", self.path);
                }
            }
        }
    }

    fn finish_read(
        &mut self,
        reload: Reload,
        base: Version,
        result: Result<ReadNote, Error>,
        cx: &mut Context<Self>,
    ) {
        let ReadNote {
            note,
            edits,
            merged,
        } = match result {
            Ok(read) => read,
            Err(error) => {
                self.requests.copy = false;
                return match error {
                    Error::NotFound(_) => self.meet_problem(Problem::Deleted),
                    error => self.fail(error, cx),
                };
            }
        };
        let compares = reload != Reload::Replace;
        let current = self.text(cx).version();
        if compares && self.file.revision == Some(note.revision) {
            self.requests.write |= self.problem.take().is_some();
            return;
        }
        let has_same_text = current == base && edits.is_empty();
        let is_unsaved = self.file.version != Some(current);
        let merged = merged.filter(|_| compares);
        let was_saved = self.file.version == Some(base);
        if compares && current != base && was_saved {
            // Nothing was merged, because the user began to type after the read had begun.
            self.requests.read = Some(reload);
            return;
        }
        if compares && is_unsaved && !has_same_text && merged.is_none() {
            return self.meet_problem(Problem::Changed(Arc::new(note)));
        }
        if current != base {
            self.requests.read = Some(reload);
            return;
        }
        let (edits, file) = match merged {
            Some(merged) => (merged.edits, Some(merged.file)),
            None => (edits, None),
        };
        let edited = self.buffer.update(cx, |buffer, cx| {
            buffer.reload(edits, cx).map(|()| buffer.snapshot())
        });
        match edited {
            Ok(text) => {
                self.problem = None;
                self.autosave = None;
                self.requests.write |= file.is_some();
                self.file = match file {
                    Some(file) => FileVersion {
                        revision: Some(note.revision),
                        version: None,
                        text: Some(file),
                    },
                    None => FileVersion::same_as(text, note.revision),
                };
                self.requests.copy = false;
                if self.is_read_only && self.draft.take().is_some() {
                    self.has_set_text_aside = true;
                }
                if let Some(copy) = self.copy.take() {
                    cx.emit(DocumentEvent::CopySaved(copy.saved.path));
                }
            }
            Err(error) => {
                self.requests.copy = false;
                log::error!("could not reload {}: {error}", self.path);
                self.meet_problem(Problem::Changed(Arc::new(note)));
            }
        }
    }

    fn finish_write(
        &mut self,
        path: VaultPath,
        text: Snapshot,
        result: Result<Saved, Error>,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(saved) => {
                self.problem = None;
                self.file = FileVersion::same_as(text, saved.revision);
                let someone_waits = !self.waiting_for_idle.is_empty();
                self.requests.write |= someone_waits && self.is_unsaved(cx);
            }
            Err(Error::ReadOnly(_)) => {
                self.follow_permission(cx);
                self.requests.write = true;
            }
            Err(Error::NotFound(_)) if path != self.path => self.requests.write = true,
            Err(Error::Conflict { .. } | Error::NotFound(_) | Error::AlreadyExists(_)) => {
                self.take_stamp_back(text.version(), cx);
                self.requests
                    .read
                    .get_or_insert(Reload::Compare { seen: None });
            }
            Err(error) => self.fail(error, cx),
        }
    }

    fn meet_problem(&mut self, problem: Problem) {
        self.problem = Some(problem);
        self.requests.draft = true;
    }

    fn fail(&mut self, error: Error, cx: &mut Context<Self>) {
        log::error!("{}: {error}", self.path);
        if !self.is_unsaved(cx) {
            return;
        }
        self.meet_problem(Problem::Failed(Arc::new(error)));
        if self.autosave.is_none() {
            self.schedule_save(RETRY_DELAY, cx);
        }
    }

    /// Whether the user has to say which version of the note stays.
    fn must_choose(&self) -> bool {
        matches!(self.problem, Some(Problem::Changed(_) | Problem::Deleted))
    }

    /// What is left to do when the app ends without time to ask or to wait for the worker.
    pub(crate) fn last_write(&self, cx: &App) -> Option<LastWrite> {
        let text = self.text(cx);
        if self.flushed(cx) != Flushed::Unsaved {
            return None;
        }
        Some(LastWrite {
            storage: self.storage.clone(),
            path: self.path.clone(),
            base: self.file.revision.filter(|_| !self.must_choose()),
            draft: self.draft.as_ref().map(|draft| draft.id.clone()),
            text,
        })
    }
}

/// Text to save while the app ends. It goes into the note, or else becomes a draft.
pub(crate) struct LastWrite {
    storage: Storage,
    path: VaultPath,
    base: Option<Revision>,
    draft: Option<DraftId>,
    text: Snapshot,
}

impl LastWrite {
    pub fn run(self) {
        let text = self.text.to_string();
        let saved = self
            .base
            .map(|base| self.storage.save_typing(&self.path, base, &text));
        if let Some(Ok(_)) = saved {
            return;
        }
        let kept = self
            .storage
            .keep(&self.path, self.draft.as_ref(), self.base, text);
        if let Err(error) = kept {
            log::error!("could not keep the text of {}: {error}", self.path);
        }
    }
}

impl Step {
    fn run(self, storage: &Storage) -> Outcome {
        match self {
            Self::Read {
                path,
                reload,
                base,
                ancestor,
                known,
            } => Outcome::Read {
                reload,
                base: base.version(),
                result: storage.read(&path).map(|note| {
                    if let Some((_, text)) = known.filter(|(known, _)| *known != note.revision) {
                        storage.keep_version(&path, &text.to_string());
                    }
                    let text = base.to_string();
                    let ancestor = ancestor.map(|ancestor| ancestor.to_string());
                    let merged = ancestor.and_then(|ancestor| merge(&ancestor, &text, &note.text));
                    let merged = merged.map(|merged| MergedText {
                        edits: text_edits(&text, &merged),
                        file: Buffer::new(&note.text).snapshot(),
                    });
                    ReadNote {
                        edits: text_edits(&text, &note.text),
                        merged,
                        note,
                    }
                }),
            },
            Self::Copy {
                path,
                previous,
                text,
            } => Outcome::Copied {
                version: text.version(),
                result: storage.save_copy(&path, previous, &text.to_string()),
            },
            Self::Write {
                path,
                revision,
                text,
            } => {
                let content = text.to_string();
                let result = match revision {
                    Some(revision) => storage.save_typing(&path, revision, &content),
                    None => storage.create(&path, &content),
                };
                Outcome::Written { path, text, result }
            }
            Self::KeepDraft {
                path,
                previous,
                base,
                text,
            } => Outcome::Drafted {
                version: text.version(),
                result: storage.keep(&path, previous.as_ref(), base, text.to_string()),
            },
            Self::DropDraft(id) => Outcome::DraftDropped(storage.discard(&id)),
        }
    }
}

/// A text with the changes of both sides, or `None` when they are about the same lines or the sides
/// are the same.
fn merge(ancestor: &str, text: &str, file: &str) -> Option<String> {
    if text == file {
        return None;
    }
    match merge_markdown(ancestor.as_bytes(), text.as_bytes(), file.as_bytes()) {
        Merge::Clean(merged) => String::from_utf8(merged.into_owned()).ok(),
        Merge::Conflict(_) => None,
    }
}
