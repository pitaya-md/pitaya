//! One note that several people edit at once: the text they share, who is there, and what they say
//! to each other. It talks to no server and starts no threads, so whoever runs a [`Session`] gives it
//! what arrives and the time, and does what it asks for.

mod parts;
mod presence;
mod session;
mod shared_note;
mod sharing;

pub use parts::body_start;
pub use presence::{Color, Me, Person, Selection};
pub use session::{Action, FileRole, LocalNote, MAX_NOTE_BYTES, Session, Status};
pub use shared_note::{Applied, Edit, SharedNote};
pub use sharing::{Attempts, Reached, Sharing, Standing, Step};

use thiserror::Error;

/// Something that another computer sent cannot be read. What can be read still counts.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error("cannot read what another person sent: {0}")]
pub struct MalformedUpdate(String);
