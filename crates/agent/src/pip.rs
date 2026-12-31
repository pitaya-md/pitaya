use std::{collections::VecDeque, sync::Arc};

use agent_tools::{Lent, ToolError, Toolbox};
use language_model::{Provider, Tool};
use vault::{Vault, VaultPath};

use crate::{Conversation, folder_request::FolderRequest};

/// One open conversation and the tools it uses. They belong together: Pip may keep what it read only
/// for as long as it could read it again.
pub struct Pip {
    pub(crate) conversation: Conversation,
    pub(crate) toolbox: Toolbox,
    /// What the model got last, before the conversation.
    pub(crate) offered: Option<Vec<Tool>>,
    /// What the person has to answer before the turn goes on.
    pub(crate) requests: VecDeque<FolderRequest>,
}

/// Who answers.
#[derive(Clone)]
pub struct ModelChoice {
    pub provider: Arc<dyn Provider>,
    /// Its id.
    pub model: String,
}

impl Pip {
    /// Goes on with a saved conversation, or begins a new one with the default. An attached note that
    /// is gone is not handed over again.
    pub fn open(vault: Vault, mut conversation: Conversation) -> Result<Self, ToolError> {
        conversation.forget_notes();
        let toolbox = Toolbox::new(vault.clone(), crate::id());
        conversation
            .attached
            .retain(|attached| vault.read(&attached.note).is_ok());
        for attached in &conversation.attached {
            toolbox.lent().add(attached.note.clone())?;
        }
        Ok(Self {
            conversation,
            toolbox,
            offered: None,
            requests: VecDeque::new(),
        })
    }

    pub fn conversation(&self) -> &Conversation {
        &self.conversation
    }

    /// Hands over notes with the next question. Pip reads them in this conversation only, and nothing
    /// else in their folders. A note that this person cannot reach is not in their vault.
    pub fn attach(&mut self, notes: Vec<VaultPath>) -> Result<(), ToolError> {
        for note in &notes {
            self.toolbox.lent().add(note.clone())?;
        }
        self.conversation.attach(notes);
        Ok(())
    }

    /// The attached notes, and folders that Pip may read until this conversation closes. The person
    /// can change it while Pip answers.
    pub fn lent(&self) -> &Lent {
        self.toolbox.lent()
    }

    /// The attached notes that moved keep their place, and those that Pip lost leave.
    pub fn follow_lent(&mut self) {
        let moves = self.toolbox.lent().take_moves();
        let lent = self.toolbox.lent().places();
        let before = self.conversation.attached.clone();
        let attached = &mut self.conversation.attached;
        for (from, to) in moves {
            let moved = attached.iter_mut().filter(|attached| attached.note == from);
            moved.for_each(|attached| attached.note = to.clone());
        }
        attached.retain(|attached| lent.contains(&attached.note));
        if *attached != before {
            self.conversation.forget_originals();
        }
    }

    /// The thoughts of a model belong to the tools and instructions that it had.
    pub(crate) fn offer(&mut self, tools: &[Tool]) {
        let has_changed = |offered: &Vec<Tool>| offered != tools;
        if self.offered.as_ref().is_some_and(has_changed) {
            self.conversation.forget_originals();
        }
        self.offered = Some(tools.to_vec());
    }

    /// The person changed the account or the provider, and the new one cannot read what the one
    /// before wrote for itself.
    pub fn change_account(&mut self) {
        self.conversation.forget_originals();
    }

    /// Nothing that Pip can no longer read goes to the model again.
    pub(crate) fn forget_what_was_lost(&mut self) {
        self.follow_lent();
        if !self.toolbox.still_reaches_what_it_read() {
            self.conversation.forget_notes();
            self.toolbox.forget_what_it_read();
        }
    }
}
