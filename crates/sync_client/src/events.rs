use std::{
    io::{BufRead, BufReader, Read, Take},
    time::Duration,
};

use serde::Deserialize;
use sync::TeamId;

use crate::{Client, Method, Result, TransportError, client::Call};

const MAX_LINE: u64 = 1024 * 1024;
pub(crate) const EVENTS_TIMEOUT: Duration = Duration::from_secs(5 * 60);

/// Something happened in the vault. The payload is not passed on, because the change feed tells the
/// same with nothing missing or out of order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServerEvent {
    /// The server only shows that the connection works.
    Ping,
    Changed,
    /// Someone joined or left the vault, or may do something else in it now.
    PeopleChanged,
}

const PEOPLE_EVENTS: [&[u8]; 6] = [
    b"access_changed",
    b"key_granted",
    b"member_joined",
    b"member_key_changed",
    b"member_removed",
    b"member_role_changed",
];

/// Something changed for an account outside of an open vault. The server does not repeat what it told
/// while nobody listened, so whoever listens reads its teams and invitations after every connection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AccountEvent {
    /// The server only shows that the connection works.
    Ping,
    /// The team, its people, its vaults, who opens them, or the invitations that it sent.
    TeamChanged(TeamId),
    /// The account made, joined or lost a team.
    TeamsChanged,
    /// The invitations for the email of the account.
    InvitesChanged,
    /// The server may have missed something.
    Reset,
}

impl AccountEvent {
    fn of(message: &Message) -> Option<Self> {
        #[derive(Deserialize)]
        struct Changed {
            team_id: TeamId,
        }
        Some(match message.name.as_slice() {
            b"ping" => Self::Ping,
            b"team_changed" => serde_json::from_slice(&message.data)
                .map_or(Self::Reset, |changed: Changed| {
                    Self::TeamChanged(changed.team_id)
                }),
            b"teams_changed" => Self::TeamsChanged,
            b"invites_changed" => Self::InvitesChanged,
            b"reset" => Self::Reset,
            _ => return None,
        })
    }
}

impl From<&Message> for ServerEvent {
    fn from(message: &Message) -> Self {
        match message.name.as_slice() {
            b"ping" => Self::Ping,
            name if PEOPLE_EVENTS.contains(&name) => Self::PeopleChanged,
            _ => Self::Changed,
        }
    }
}

#[derive(Default)]
struct Message {
    name: Vec<u8>,
    data: Vec<u8>,
}

/// Server-sent events. Each step blocks until the server sends something.
struct Messages {
    lines: BufReader<Take<Box<dyn Read + Send>>>,
}

impl Messages {
    fn new(body: Box<dyn Read + Send>) -> Self {
        Self {
            lines: BufReader::new(body.take(MAX_LINE)),
        }
    }

    fn read(&mut self) -> Result<Option<Message>, TransportError> {
        let mut message = Message::default();
        let mut has_content = false;
        let mut line = Vec::new();
        loop {
            line.clear();
            self.lines.get_mut().set_limit(MAX_LINE);
            let read = self
                .lines
                .read_until(b'\n', &mut line)
                .map_err(|error| TransportError::Failed(error.to_string()))?;
            if read == 0 || !line.ends_with(b"\n") {
                return Ok(None);
            }
            match line.trim_ascii_end() {
                b"" if has_content => return Ok(Some(message)),
                b"" => {}
                field => {
                    if let Some(name) = field.strip_prefix(b"event:") {
                        message.name = name.trim_ascii().to_vec();
                        has_content = true;
                    } else if let Some(data) = field.strip_prefix(b"data:") {
                        message.data = data.trim_ascii().to_vec();
                        has_content = true;
                    }
                }
            }
        }
    }
}

/// What happens in a vault. Each step blocks until the server sends something.
pub struct EventStream(Messages);

impl EventStream {
    pub(crate) fn new(body: Box<dyn Read + Send>) -> Self {
        Self(Messages::new(body))
    }
}

impl Iterator for EventStream {
    type Item = Result<ServerEvent, TransportError>;

    fn next(&mut self) -> Option<Self::Item> {
        let message = self.0.read().transpose()?;
        Some(message.map(|message| ServerEvent::from(&message)))
    }
}

/// What happens to an account. Each step blocks until the server sends something.
pub struct AccountEvents(Messages);

impl Iterator for AccountEvents {
    type Item = Result<AccountEvent, TransportError>;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            match self.0.read().transpose()? {
                Ok(message) => match AccountEvent::of(&message) {
                    Some(event) => return Some(Ok(event)),
                    None => continue,
                },
                Err(error) => return Some(Err(error)),
            }
        }
    }
}

impl Client {
    /// Listens for what happens to the account, when the server announces that it tells. The stream
    /// ends after a few minutes, and whoever listens opens a new one.
    pub fn account_events(&self) -> Result<AccountEvents> {
        let mut call = Call::new(Method::Get, "/account/v1/events")
            .timeout(EVENTS_TIMEOUT)
            .header("Accept", "text/event-stream");
        call.is_repeatable = false;
        Ok(AccountEvents(Messages::new(self.send(&call)?.body)))
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    #[test]
    fn reads_events_and_skips_comments_and_cut_ones() {
        let text = ": hello\n\nid: 7\nevent: file_updated\ndata: {\"a\":1}\n\nevent: ping\r\n\
                    data: {}\r\n\r\ndata: x\n\nevent: file_del";
        let events: Vec<_> = EventStream::new(Box::new(Cursor::new(text)))
            .map(Result::unwrap)
            .collect();
        assert_eq!(
            events,
            [
                ServerEvent::Changed,
                ServerEvent::Ping,
                ServerEvent::Changed
            ]
        );
    }

    #[test]
    fn reads_what_happens_to_an_account() {
        let text = "retry: 5000\n\nevent: team_changed\ndata: {\"team_id\":\"t-1\"}\n\n\
                    event: from_the_future\ndata: {}\n\nevent: invites_changed\ndata: {}\n\n\
                    event: team_changed\ndata: {}\n\n";
        let events: Vec<_> = AccountEvents(Messages::new(Box::new(Cursor::new(text))))
            .map(Result::unwrap)
            .collect();
        assert_eq!(
            events,
            [
                AccountEvent::TeamChanged(TeamId::new("t-1")),
                AccountEvent::InvitesChanged,
                AccountEvent::Reset,
            ]
        );
    }
}
