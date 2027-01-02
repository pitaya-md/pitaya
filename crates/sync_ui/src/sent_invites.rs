use std::ops::Range;

use gpui::{
    AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Window, div,
};
use language::tr;
use secrets::Secret;
use settings_ui::{SettingsRow, SettingsSection};
use ui::{TextField, copy_secret, rems_from_px};

use crate::form::button;

/// What became of an invitation.
pub struct SentInvite {
    pub email: String,
    pub outcome: InviteOutcome,
}

pub enum InviteOutcome {
    /// With the link, when the server gave one.
    Sent(Option<Secret>),
    /// The person got in at once.
    Added,
    /// The person needs none, and why.
    NotNeeded(SharedString),
    Failed(SharedString),
}

/// The invitations that left together, and those that did not.
#[derive(Default)]
pub struct SentInvites(Vec<SentInvite>);

/// A field for several addresses, which become chips once something follows them.
pub fn emails_field<V>(window: &mut Window, cx: &mut Context<V>) -> Entity<TextField> {
    cx.new(|cx| {
        TextField::new(tr!("Emails"), window, cx)
            .placeholder(tr!("One or more emails"))
            .chips(finished, cx)
    })
}

fn is_separator(letter: char) -> bool {
    letter.is_whitespace() || matches!(letter, ',' | ';')
}

/// The addresses that something follows already, so that they do not change while the person types.
fn finished(text: &str) -> Vec<Range<usize>> {
    let mut start = 0;
    let mut finished = Vec::new();
    for (at, separator) in text.match_indices(is_separator) {
        if at > start && is_email(&text[start..at]) {
            finished.push(start..at);
        }
        start = at + separator.len();
    }
    finished
}

fn is_email(text: &str) -> bool {
    let parts = text.split_once('@');
    parts.is_some_and(|(name, domain)| {
        let is_domain = domain.contains('.') && !domain.starts_with('.') && !domain.ends_with('.');
        !name.is_empty() && is_domain && !domain.contains('@')
    })
}

/// Each address once, in the order of the text, or what is wrong with it.
pub fn emails(text: &str) -> Result<Vec<String>, SharedString> {
    let words = text.split(is_separator).filter(|word| !word.is_empty());
    let (good, bad): (Vec<_>, Vec<_>) = words
        .map(str::to_lowercase)
        .partition(|word| is_email(word));
    if !bad.is_empty() {
        return Err(tr!("Not an email address: {bad}", bad = bad.join(", ")).into());
    }
    let mut emails: Vec<String> = Vec::new();
    for email in good {
        if !emails.contains(&email) {
            emails.push(email);
        }
    }
    Ok(emails)
}

impl SentInvites {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Adds what became of more invitations. A second try replaces the first.
    pub fn keep(&mut self, sent: Vec<SentInvite>) {
        for new in sent {
            let mut known = self.0.iter_mut();
            match known.find(|known| known.email == new.email) {
                Some(known) => *known = new,
                None => self.0.push(new),
            }
        }
    }

    /// The addresses whose invitations did not leave.
    pub fn failed(&self) -> Vec<String> {
        let failed = self.0.iter();
        let failed = failed.filter(|sent| matches!(sent.outcome, InviteOutcome::Failed(_)));
        failed.map(|sent| sent.email.clone()).collect()
    }

    /// The links by email.
    pub fn links(&self) -> impl Iterator<Item = (&str, &Secret)> {
        self.0.iter().filter_map(|sent| match &sent.outcome {
            InviteOutcome::Sent(Some(link)) => Some((sent.email.as_str(), link)),
            _ => None,
        })
    }

    fn count(&self, is_counted: impl Fn(&InviteOutcome) -> bool) -> usize {
        let outcomes = self.0.iter().map(|sent| &sent.outcome);
        outcomes.filter(|outcome| is_counted(outcome)).count()
    }

    /// Whether someone has to answer an invitation.
    pub fn has_invitations(&self) -> bool {
        self.count(|outcome| matches!(outcome, InviteOutcome::Sent(_))) > 0
    }

    pub fn title(&self) -> String {
        let sent = self.count(|outcome| matches!(outcome, InviteOutcome::Sent(_)));
        let added = self.count(|outcome| matches!(outcome, InviteOutcome::Added));
        match (sent, added) {
            (0, 0) => tr!("No Invitation Left").to_string(),
            (0, 1) => tr!("One Person Added").to_string(),
            (0, count) => tr!("{count} People Added"),
            (1, _) => tr!("Invitation Ready").to_string(),
            (count, _) => tr!("{count} Invitations Ready"),
        }
    }

    /// Each address with its link. The names of the buttons start with `id`.
    pub fn list(&self, id: &'static str) -> impl IntoElement + use<> {
        let rows = self.0.iter().map(|sent| {
            let row = SettingsRow::new(format!("{id}.sent-{}", sent.email), sent.email.clone());
            match &sent.outcome {
                InviteOutcome::Sent(link) => row.children(link.clone().map(|link| {
                    button(
                        format!("{id}.copy-{}", sent.email),
                        tr!("Copy Link"),
                        false,
                        false,
                        move |window, cx| copy_secret(link.expose(), window, cx),
                    )
                })),
                InviteOutcome::Added => row.description(tr!("Is in the vault now")),
                InviteOutcome::NotNeeded(why) => row.description(why.clone()),
                InviteOutcome::Failed(problem) => row.problem(Some(problem.clone())),
            }
        });
        div()
            .id(id)
            .max_h(rems_from_px(320.))
            .overflow_y_scroll()
            .child(SettingsSection::untitled().children(rows))
    }
}
