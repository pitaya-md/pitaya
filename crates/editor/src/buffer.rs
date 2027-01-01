use gpui::{Context, EventEmitter};
use std::{
    ops::{Deref, Range},
    sync::Arc,
    time::Duration,
};
use text::{ChangeSet, EditError, EditKind, Selections, Transaction};

#[derive(Clone, Debug)]
pub enum BufferEvent {
    /// Emitted once per change, in order, after the buffer holds the new text.
    Edited(Arc<Transaction>),
}

/// The text of one document and its undo history. Several editors can show the same buffer.
pub struct Buffer {
    text: text::Buffer,
}

impl EventEmitter<BufferEvent> for Buffer {}

impl Deref for Buffer {
    type Target = text::Buffer;

    fn deref(&self) -> &text::Buffer {
        &self.text
    }
}

impl Buffer {
    pub fn new(text: &str) -> Self {
        Self {
            text: text::Buffer::new(text),
        }
    }

    /// Whether only [`Buffer::reload`] changes the text, whoever else tries.
    pub fn set_read_only(&mut self, is_read_only: bool) {
        self.text.set_read_only(is_read_only);
    }

    pub fn set_undo_grouping_interval(&mut self, interval: Duration) {
        self.text.set_undo_grouping_interval(interval);
    }

    /// Edits without a selection of their own. Undoing them leaves a caret where the text changed.
    pub fn edit<I, T>(&mut self, edits: I, cx: &mut Context<Self>) -> Result<(), EditError>
    where
        I: IntoIterator<Item = (Range<usize>, T)>,
        T: Into<Arc<str>>,
    {
        let edited = self.text.edit(edits, cx.background_executor().now())?;
        emit(edited, cx);
        Ok(())
    }

    /// The same for the text of the file, which also shows in a read-only buffer.
    pub fn reload<I, T>(&mut self, edits: I, cx: &mut Context<Self>) -> Result<(), EditError>
    where
        I: IntoIterator<Item = (Range<usize>, T)>,
        T: Into<Arc<str>>,
    {
        let edited = self.text.reload(edits, cx.background_executor().now())?;
        emit(edited, cx);
        Ok(())
    }

    /// Applies a change and records the selections that undo and redo restore.
    pub fn transact(
        &mut self,
        changes: ChangeSet,
        kind: EditKind,
        before: Selections,
        after: Selections,
        cx: &mut Context<Self>,
    ) -> Result<(), EditError> {
        let now = cx.background_executor().now();
        let edited = self.text.transact(changes, kind, before, after, now)?;
        emit(edited, cx);
        Ok(())
    }

    /// Applies a change of the app that is no undo step of its own: undoing the step before it also
    /// takes it back, and what was undone can still be redone.
    pub fn amend(&mut self, changes: ChangeSet, cx: &mut Context<Self>) -> Result<(), EditError> {
        let edited = self.text.amend(changes)?;
        emit(edited, cx);
        Ok(())
    }

    /// Applies what someone else changed in the same text, also in a read-only buffer. Undo and redo
    /// leave it alone.
    pub fn receive(&mut self, changes: ChangeSet, cx: &mut Context<Self>) -> Result<(), EditError> {
        let edited = self.text.receive(changes)?;
        emit(edited, cx);
        Ok(())
    }

    /// Until [`Buffer::end_undo_group`], every edit undoes as one step. A group inside of another
    /// one belongs to that.
    pub fn start_undo_group(&mut self) {
        self.text.start_undo_group();
    }

    pub fn end_undo_group(&mut self) {
        self.text.end_undo_group();
    }

    /// Reverts the last undo step and returns the selections from before it.
    pub fn undo(&mut self, cx: &mut Context<Self>) -> Option<Selections> {
        let (undone, selections) = self.text.undo(cx.background_executor().now())?;
        emit(Some(undone), cx);
        Some(selections)
    }

    /// Reapplies the last undone step and returns the selections from after it.
    pub fn redo(&mut self, cx: &mut Context<Self>) -> Option<Selections> {
        let (redone, selections) = self.text.redo(cx.background_executor().now())?;
        emit(Some(redone), cx);
        Some(selections)
    }
}

fn emit(edited: Option<Transaction>, cx: &mut Context<Buffer>) {
    if let Some(edited) = edited {
        cx.emit(BufferEvent::Edited(Arc::new(edited)));
        cx.notify();
    }
}
