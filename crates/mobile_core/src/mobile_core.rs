//! What the mobile app calls in Rust. Every function here blocks and belongs off the main thread,
//! which the Expo module `pitaya-core` takes care of. Rules live in the crates that the desktop uses
//! too, so this one only puts them into types that Swift and Kotlin can hold.

#[cfg(target_os = "android")]
mod android;
mod error;
mod marketplace;
mod open_vault;
mod phone_keychain;
mod recent_notes;
mod server;
mod themes;

pub use error::{CoreError, Problem};
pub use marketplace::{
    BlockedItem, InstalledItem, ItemGroup, ItemGroupKind, ItemKind, ItemListing, ItemOrder,
    Marketplace, MarketplaceItem, TakenBack, permission_words,
};
pub use open_vault::{ChangeReason, KeptVersion, OpenVault, TextFile, VaultEntry, VaultIdentity};
pub use phone_keychain::{KeychainFailure, PhoneKeychain};
pub use recent_notes::{NoteSummary, recent_notes};
pub use server::{Account, InviteRole, Protection, Server, ServerVault, VaultAccess};
pub use themes::{ThemeManifest, builtin_themes, community_themes, read_theme_manifest};

uniffi::setup_scaffolding!();
