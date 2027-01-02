//! The account and file endpoints of the sync server, and the session kept in the system's
//! keychain.
//!
//! Every method that reaches the server or the keychain blocks. Call them from a background thread.

mod account;
mod agent_changes;
mod agent_session;
mod agents;
mod browser_sign_in;
mod client;
mod clock;
mod compression;
mod error;
mod events;
mod files;
mod http;
mod invites;
mod profile;
mod public_templates;
mod rooms;
mod server_url;
mod session;
mod shares;
mod sharing;
mod slot;
mod teams;
mod templates;
mod transport;
mod vaults;

pub use account::{Account, SignedIn};
pub use agent_changes::{AgentChangedNote, AgentRun, RunStart};
pub use agent_session::{AgentLine, AgentReach, AgentSession, InvalidAgentLine};
pub use agents::{
    AgentAccess, AgentChange, AgentFolders, AgentGrant, AgentMode, CreatedAgentAccess,
};
pub use browser_sign_in::{BrowserPage, BrowserSignIn};
pub use client::{Client, ClientOptions, DeviceInfo};
pub use clock::{Clock, SystemClock};
pub use error::{Error, Result};
pub use events::{AccountEvent, AccountEvents, EventStream, ServerEvent};
pub use files::{Content, FileIndex, VaultFiles};
pub use http::HttpTransport;
pub use invites::{InvalidInviteLink, InviteLink, InviteSecrets, Joined};
pub use profile::picture_type;
pub use public_templates::{InvalidTemplateSlug, TemplateSlug};
pub use rooms::{Room, RoomEvent};
pub use server_url::{InvalidServerUrl, ServerUrl};
pub use session::DeletedAccount;
pub use shares::{InvalidPageLink, PublicLink, PublicLinks, SharedPageLink};
pub use sharing::{CreatedInvite, GroupChange, NewInvite, SettingsChange};
pub use slot::{AccountSlot, KnownAccount};
pub use teams::{CreatedTeamInvite, NewTeamInvite, TeamInviteKey, VaultGrant};
pub use templates::{OutgoingTemplate, TemplateReaders};
pub use transport::{Method, Request, Response, Transport, TransportError};
pub use vaults::{NewVault, VaultKeyAccess};

language::translations!();
