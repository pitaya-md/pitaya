use serde::{Deserialize, Deserializer};
use zeroize::Zeroizing;

use super::{Listing, Rejected, WireError, null_as_default, optional, parse_items};
use crate::{
    DeviceId, EncodingError, KdfSalt, PublicKey, RecoveryWrappedIdentityKey, Role, SealedVaultKey,
    UserId, VaultKey, WrappedIdentityKey,
    crypto::{ITERATIONS, MEMORY_KIB, PARALLELISM},
};

/// How an account proves its password.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Prelogin {
    /// The account has no derived keys, so signing in sends the password itself.
    PlainPassword,
    Derived {
        salt: KdfSalt,
    },
}

#[derive(Deserialize)]
struct RawPrelogin {
    #[serde(default, deserialize_with = "null_as_default")]
    kdf_version: u32,
    #[serde(default, deserialize_with = "optional")]
    kdf_salt: Option<KdfSalt>,
    #[serde(default, deserialize_with = "null_as_default")]
    kdf: RawKdf,
}

#[derive(Default, Deserialize)]
struct RawKdf {
    algorithm: Option<String>,
    memory_kib: Option<u32>,
    iterations: Option<u32>,
    parallelism: Option<u32>,
}

impl RawKdf {
    fn is_supported(&self) -> bool {
        self.algorithm
            .as_deref()
            .is_none_or(|name| name == "argon2id")
            && self.memory_kib.is_none_or(|kib| kib == MEMORY_KIB)
            && self.iterations.is_none_or(|count| count == ITERATIONS)
            && self.parallelism.is_none_or(|lanes| lanes == PARALLELISM)
    }
}

impl Prelogin {
    pub fn parse(json: &[u8]) -> Result<Self, WireError> {
        let raw: RawPrelogin = serde_json::from_slice(json)?;
        match raw.kdf_version {
            0 => Ok(Self::PlainPassword),
            1 if raw.kdf.is_supported() => Ok(Self::Derived {
                salt: raw.kdf_salt.ok_or(WireError::MissingSalt)?,
            }),
            _ => Err(WireError::UnsupportedKdf),
        }
    }
}

/// The key material the server stores for an account.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct AccountKeyRecord {
    #[serde(default, deserialize_with = "null_as_default")]
    pub kdf_version: u32,
    #[serde(default, deserialize_with = "optional")]
    pub kdf_salt: Option<KdfSalt>,
    #[serde(default, deserialize_with = "optional")]
    pub public_key: Option<PublicKey>,
    #[serde(default, deserialize_with = "optional")]
    pub encrypted_private_key: Option<WrappedIdentityKey>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub has_recovery: bool,
}

impl AccountKeyRecord {
    pub fn parse(json: &[u8]) -> Result<Self, WireError> {
        Ok(serde_json::from_slice(json)?)
    }
}

/// What a password reset needs to keep the identity key instead of replacing it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct RecoveryRecord {
    #[serde(default, deserialize_with = "optional")]
    pub public_key: Option<PublicKey>,
    #[serde(default, deserialize_with = "optional")]
    pub recovery_wrapped_private_key: Option<RecoveryWrappedIdentityKey>,
}

impl RecoveryRecord {
    pub fn parse(json: &[u8]) -> Result<Self, WireError> {
        Ok(serde_json::from_slice(json)?)
    }
}

/// What an account says about its owner.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Profile {
    pub id: UserId,
    pub email: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub display_name: String,
    /// The path of the photo on the server.
    #[serde(default, rename = "avatar_url", deserialize_with = "path_on_server")]
    pub photo: Option<String>,
    #[serde(
        default,
        rename = "email_verified",
        deserialize_with = "null_as_default"
    )]
    pub is_email_confirmed: bool,
}

impl Profile {
    pub fn parse(json: &[u8]) -> Result<Self, WireError> {
        Ok(serde_json::from_slice(json)?)
    }
}

/// Another address would have the app ask another server.
pub(super) fn path_on_server<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<String>, D::Error> {
    let path = Option::<String>::deserialize(deserializer)?;
    Ok(path.filter(|path| path.starts_with('/')))
}

/// A device that is signed in to the account.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Device {
    pub id: DeviceId,
    #[serde(default, rename = "device_name", deserialize_with = "null_as_default")]
    pub name: String,
    #[serde(default, rename = "device_type", deserialize_with = "null_as_default")]
    pub kind: String,
    #[serde(default, deserialize_with = "optional")]
    pub last_seen_at: Option<String>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub revoked: bool,
    #[serde(default)]
    pub is_current: Option<bool>,
}

pub fn parse_devices(json: &[u8]) -> Result<Vec<Device>, WireError> {
    parse_items(json, "devices")
}

/// The caller's own sealed vault key. `None` until a member grants it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct VaultKeyRecord {
    #[serde(default, deserialize_with = "optional")]
    pub encrypted_key: Option<SealedVaultKey>,
}

impl VaultKeyRecord {
    pub fn parse(json: &[u8]) -> Result<Self, WireError> {
        Ok(serde_json::from_slice(json)?)
    }
}

/// The key of a vault that the server keeps itself.
pub fn parse_managed_vault_key(json: &[u8]) -> Result<VaultKey, WireError> {
    #[derive(Deserialize)]
    struct Raw {
        encrypted_key: String,
    }
    let raw: Raw = serde_json::from_slice(json)?;
    Ok(VaultKey::from_base64(&Zeroizing::new(raw.encrypted_key))?)
}

/// A member who is waiting for someone to seal the vault key for them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingVaultKey {
    pub user_id: UserId,
    pub role: Role,
    pub public_key: Option<PublicKey>,
}

#[derive(Deserialize)]
struct RawPendingVaultKey {
    user_id: String,
    role: Role,
    #[serde(default, deserialize_with = "optional")]
    public_key: Option<String>,
}

pub fn parse_pending_vault_keys(json: &[u8]) -> Result<Listing<PendingVaultKey>, WireError> {
    let members: Vec<RawPendingVaultKey> = parse_items(json, "pending")?;
    Ok(Listing::collect(members.into_iter().map(|member| {
        let public_key = parse_public_key(&member.user_id, member.public_key.as_deref())?;
        Ok(PendingVaultKey {
            user_id: UserId::new(member.user_id),
            role: member.role,
            public_key,
        })
    })))
}

pub(super) fn parse_public_key(
    user_id: &str,
    encoded: Option<&str>,
) -> Result<Option<PublicKey>, Rejected> {
    encoded
        .map(str::parse)
        .transpose()
        .map_err(|reason: EncodingError| Rejected {
            key: user_id.to_owned(),
            reason: reason.into(),
        })
}
