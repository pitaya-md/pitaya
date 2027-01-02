use gpui::{App, AppContext, Context, Entity, SharedString, Subscription, Window};
use language::tr;
use markdown_ui::{MessageField, MessageFieldEvent};
use memory::{
    MemoryId,
    store::{Suggestion, Unreviewed},
};
use vault::{Revision, VaultPath};

use super::{MemoryPage, rows::Key, words::split};

/// The text of an agent while the person corrects it. It belongs to what the person saw when they
/// began, so it stays when that changes or is gone.
pub(super) struct Correction {
    pub of: Corrected,
    pub title: SharedString,
    pub about: SharedString,
    pub field: Entity<MessageField>,
    properties: String,
    start: String,
    _events: Subscription,
}

#[derive(Clone)]
pub(super) enum Corrected {
    Suggestion(Box<Suggestion>),
    Memory {
        id: MemoryId,
        path: VaultPath,
        seen: Revision,
    },
}

impl Correction {
    /// `note` is the whole text that the person starts from. They see it without its properties.
    pub fn new(
        of: Corrected,
        note: &str,
        title: SharedString,
        about: SharedString,
        window: &mut Window,
        cx: &mut Context<MemoryPage>,
    ) -> Self {
        let (properties, start) = split(note);
        let field = cx.new(|cx| MessageField::for_text(tr!("Corrected Text"), start, window, cx));
        let events = cx.subscribe_in(&field, window, |this, field, event, window, cx| {
            if matches!(event, MessageFieldEvent::Cancelled) {
                this.leave_correction(field, window, cx);
            }
        });
        Self {
            of,
            title,
            about,
            field,
            properties: properties.to_owned(),
            start: start.to_owned(),
            _events: events,
        }
    }

    pub fn is_changed(&self, cx: &App) -> bool {
        self.field.read(cx).text(cx) != self.start
    }

    /// Follows the memory to where it waits now, which a rename changes. Says where that is.
    pub fn follow(&mut self, waiting: &[Unreviewed]) -> Option<Key> {
        let Corrected::Memory { id, path, .. } = &mut self.of else {
            return None;
        };
        if waiting.iter().any(|memory| memory.path == *path) {
            return None;
        }
        let mut same = waiting.iter().filter(|memory| memory.memory.id == *id);
        let (Some(memory), None) = (same.next(), same.next()) else {
            return None;
        };
        *path = memory.path.clone();
        Some(self.of.key())
    }

    pub fn note(&self, cx: &App) -> String {
        format!("{}{}", self.properties, self.field.read(cx).text(cx))
    }
}

impl Corrected {
    pub fn key(&self) -> Key {
        match self {
            Self::Suggestion(suggestion) => Key::Suggestion(suggestion.id),
            Self::Memory { path, .. } => Key::Unreviewed(path.clone()),
        }
    }

    pub fn path(&self) -> &VaultPath {
        match self {
            Self::Suggestion(suggestion) => &suggestion.path,
            Self::Memory { path, .. } => path,
        }
    }
}

impl From<&Unreviewed> for Corrected {
    fn from(memory: &Unreviewed) -> Self {
        Self::Memory {
            id: memory.memory.id,
            path: memory.path.clone(),
            seen: memory.revision,
        }
    }
}
