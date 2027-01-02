//! End-to-end encrypted sync: keys, sealing, sync rules and planning.

mod access;
pub mod collab;
mod crypto;
mod hash;
mod id;
mod path;
mod plan;
mod rules;
mod sharing;
mod text;
pub mod wire;

pub use access::{Access, AccessLevel, AccessRule, Role};
pub use crypto::{
    AccountKeys, AuthKey, CryptoError, EncodingError, Fingerprint, IdentityKey, InviteKey, KdfSalt,
    MIN_PASSWORD_LENGTH, PublicKey, RecoveryKey, RecoveryWrappedIdentityKey, SealedVaultKey,
    ShareKey, VaultKey, WrapKey, WrappedIdentityKey, WrappedShareKey, WrappedVaultKey,
    is_password_long_enough,
};
pub use hash::{ContentHash, InvalidContentHash};
pub use id::{DeviceId, EventId, TeamId, UserId, VaultId};
pub use path::{InvalidSyncPath, SyncPath};
pub use plan::{
    FileState, LocalFile, NoteAuthorship, PathMap, PathSet, PlannedChange, SettledFile, SyncOp,
    SyncPlan, SyncStatus, plan_full_sync, plan_remote_change,
};
pub use rules::{SyncPreferences, SyncRules};
pub use sharing::{
    Grant, Group, PathRule, Principal, RuleEntry, UnclearRule, leftover_comment_rules,
    missing_comment_rules, notes_path, restricted_folder, rule_at,
};

language::translations!();

#[cfg(test)]
mod tests;
