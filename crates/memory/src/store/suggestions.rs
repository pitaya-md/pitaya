use jiff::Timestamp;
use vault::{Error, Revision, VaultPath, encode_like};

use super::{
    Action, Change, ChangeId, Divergence, MAX_CHARACTERS, NoteChange, Reason, Result, Store,
    StoreError, Suggestion, SuggestionId, SuggestionReview, TextEdit, change::merged,
    session::Session, text,
};
use crate::Access;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenSuggestion {
    /// Over the text that the note has now, unless it diverged.
    pub suggestion: Suggestion,
    /// Set when the person changed the same lines since, or the note appeared or is gone.
    pub divergence: Option<Divergence>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[must_use]
pub enum Answered {
    Applied {
        revision: Revision,
        /// What to undo. Nothing when the note already had the text.
        change: Option<ChangeId>,
    },
    /// The note changed in a way that the suggestion does not go with. Nothing was written and the
    /// suggestion stays.
    Changed(Divergence),
    /// The person took none of it. Nothing was written and the suggestion is gone.
    Rejected,
}

impl Store {
    /// Proposes a change to a note that the agent may read. The note stays as it is until a person
    /// accepts.
    pub fn suggest(
        &self,
        access: &Access,
        path: &VaultPath,
        edits: &[TextEdit],
        reason: Option<Reason>,
    ) -> Result<SuggestionId> {
        let session = Session::begin_for_agent(&self.vault, access)?;
        if !access.may_suggest() {
            return Err(StoreError::ReadOnly);
        }
        if !access.can_suggest(path) || !path.is_markdown() {
            return Err(StoreError::NoAccess(path.clone()));
        }
        let before = session
            .read(path)?
            .ok_or_else(|| Error::NotFound(path.clone()))?;
        let after = text::with_edits(&before, edits)?;
        if after == before {
            return Err(StoreError::NothingChanged);
        }
        text::check_secrets(&before, &after)?;
        let added: usize = edits.iter().map(|edit| edit.new.chars().count()).sum();
        if added > MAX_CHARACTERS {
            return Err(StoreError::TooLong);
        }
        let id = SuggestionId::generate();
        session.add_suggestion(&Suggestion {
            id,
            time: Timestamp::now(),
            agent: access.author(),
            run: self.run,
            reason,
            path: path.clone(),
            before: Some(before),
            after,
        })?;
        Ok(id)
    }

    /// Proposes a note that does not exist yet, in a folder that the agent may read.
    pub fn suggest_note(
        &self,
        access: &Access,
        path: &VaultPath,
        text: &str,
        reason: Option<Reason>,
    ) -> Result<SuggestionId> {
        let session = Session::begin_for_agent(&self.vault, access)?;
        if !access.may_suggest() {
            return Err(StoreError::ReadOnly);
        }
        if !access.can_suggest(path) || !path.is_markdown() {
            return Err(StoreError::NoAccess(path.clone()));
        }
        match self.vault.read_bytes(path) {
            Err(Error::NotFound(_)) => {}
            Ok(_) => return Err(Error::AlreadyExists(path.clone()).into()),
            Err(error) => return Err(error.into()),
        }
        if text.trim().is_empty() {
            return Err(StoreError::NoText);
        }
        text::check_secrets("", text)?;
        text::check_length("", text)?;
        let id = SuggestionId::generate();
        session.add_suggestion(&Suggestion {
            id,
            time: Timestamp::now(),
            agent: access.author(),
            run: self.run,
            reason,
            path: path.clone(),
            before: None,
            after: text.to_owned(),
        })?;
        Ok(id)
    }

    /// Oldest first.
    pub fn suggestions(&self) -> Result<Vec<OpenSuggestion>> {
        let session = Session::begin(&self.vault)?;
        let mut open = Vec::new();
        for id in session.suggestion_ids()? {
            let Some(suggestion) = session.suggestion(id)? else {
                continue;
            };
            let current = session.read(&suggestion.path)?;
            let moved = suggestion.over(current.as_deref());
            let after = &moved.as_ref().unwrap_or(&suggestion).after;
            if current.as_ref() == Some(after) {
                session.remove_suggestion(id)?;
                continue;
            }
            open.push(match moved {
                Some(suggestion) => OpenSuggestion {
                    suggestion,
                    divergence: None,
                },
                None => OpenSuggestion {
                    divergence: Some(divergence(&suggestion, current)),
                    suggestion,
                },
            });
        }
        Ok(open)
    }

    /// Takes the whole suggestion, only while the note is the one that the agent saw.
    pub fn accept_suggestion(&self, id: SuggestionId) -> Result<Answered> {
        self.apply(id, |suggestion, current| {
            let accepted = suggestion.after.clone();
            Ok(unless_changed(suggestion, current, accepted))
        })
    }

    /// Like [`Store::answer_suggestion`], with the whole text of the note as the person corrected the
    /// suggestion that they saw.
    pub fn accept_suggestion_with_edits(&self, shown: &Suggestion, text: &str) -> Result<Answered> {
        self.apply(shown.id, |suggestion, current| {
            let before = shown.before.as_deref().unwrap_or_default();
            let encoded = encode_like(before.as_bytes(), text).into_owned();
            let accepted =
                String::from_utf8(encoded).map_err(|_| Error::NotUtf8(shown.path.clone()))?;
            over_shown(suggestion, shown, current, accepted)
        })
    }

    /// Takes the hunks that the person accepted. The others are dropped, because they were answered
    /// too. What the person changed on other lines since then stays.
    pub fn answer_suggestion(&self, review: &SuggestionReview) -> Result<Answered> {
        let id = review.suggestion().id;
        if review.is_rejected() {
            self.reject_suggestion(id)?;
            return Ok(Answered::Rejected);
        }
        self.apply(id, |suggestion, current| {
            over_shown(suggestion, review.suggestion(), current, review.text())
        })
    }

    pub fn reject_suggestion(&self, id: SuggestionId) -> Result<()> {
        Session::begin(&self.vault)?.remove_suggestion(id)
    }

    /// `text` gets what the note has now, and gives nothing when the suggestion does not go with it.
    fn apply(
        &self,
        id: SuggestionId,
        text: impl FnOnce(&Suggestion, Option<&str>) -> Result<Option<String>>,
    ) -> Result<Answered> {
        let session = Session::begin(&self.vault)?;
        let suggestion = session
            .suggestion(id)?
            .ok_or(StoreError::UnknownSuggestion(id))?;
        let path = &suggestion.path;
        let current = session.read(path)?;
        let Some(accepted) = text(&suggestion, current.as_deref())? else {
            return Ok(Answered::Changed(divergence(&suggestion, current)));
        };
        let revision = Revision::of(accepted.as_bytes());
        if current.as_ref() == Some(&accepted) {
            session.remove_suggestion(id)?;
            return Ok(Answered::Applied {
                revision,
                change: None,
            });
        }
        let change = Change {
            id: ChangeId::generate(),
            time: Timestamp::now(),
            agent: Some(suggestion.agent.clone()),
            run: suggestion.run,
            action: Action::AcceptSuggestion(id),
            note: NoteChange {
                memory: None,
                path: path.clone(),
                before: current,
                after: Some(accepted),
            },
            others: Vec::new(),
        };
        match session.commit(&change) {
            Ok(()) => Ok(Answered::Applied {
                revision,
                change: Some(change.id),
            }),
            Err(StoreError::Vault(
                Error::Conflict { .. } | Error::NotFound(_) | Error::AlreadyExists(_),
            )) => {
                let current = session.read(path)?;
                Ok(Answered::Changed(divergence(&suggestion, current)))
            }
            Err(error) => Err(error),
        }
    }
}

/// `accepted` is an answer to the text that the person saw. What they changed since then stays.
fn over_shown(
    suggestion: &Suggestion,
    shown: &Suggestion,
    current: Option<&str>,
    accepted: String,
) -> Result<Option<String>> {
    if suggestion.over(shown.before.as_deref()).as_ref() != Some(shown) {
        return Err(StoreError::UnknownSuggestion(shown.id));
    }
    Ok(match (shown.before.as_deref(), current) {
        (before, current) if before == current => Some(accepted),
        (Some(before), Some(current)) => merged(before, current, &accepted),
        _ => None,
    })
}

/// `accepted` too counts as no change, because a crash may have interrupted this same answer.
fn unless_changed(
    suggestion: &Suggestion,
    current: Option<&str>,
    accepted: String,
) -> Option<String> {
    let is_expected = current == suggestion.before.as_deref() || current == Some(&accepted);
    is_expected.then_some(accepted)
}

fn divergence(suggestion: &Suggestion, current: Option<String>) -> Divergence {
    Divergence {
        path: suggestion.path.clone(),
        current,
        wanted: Some(suggestion.after.clone()),
    }
}
