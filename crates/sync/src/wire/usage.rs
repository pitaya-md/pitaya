use serde::Deserialize;

use super::WireError;

/// What an account pays for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Plan {
    Free,
    Dragon,
    #[serde(other)]
    Unknown,
}

/// How much of something an account uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Quota {
    pub used: u64,
    /// Nothing when there is no limit.
    pub limit: Option<u64>,
}

impl Quota {
    fn new(used: u64, limit: u64) -> Self {
        Self {
            used,
            limit: Some(limit).filter(|&limit| limit > 0),
        }
    }

    pub fn is_reached(self) -> bool {
        self.limit.is_some_and(|limit| self.used >= limit)
    }
}

/// The plan of an account and how much of it is used. Only what the account owns counts, so the
/// vaults that others share with it do not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Usage {
    pub plan: Plan,
    pub bytes: Quota,
    pub vaults: Quota,
    pub devices: Quota,
}

#[derive(Deserialize)]
struct RawUsage {
    plan: Plan,
    storage_used_bytes: u64,
    storage_limit_bytes: u64,
    vaults_owned: u64,
    vaults_limit: u64,
    devices: u64,
    devices_limit: u64,
}

impl Usage {
    pub fn parse(json: &[u8]) -> Result<Self, WireError> {
        let raw: RawUsage = serde_json::from_slice(json)?;
        Ok(Self {
            plan: raw.plan,
            bytes: Quota::new(raw.storage_used_bytes, raw.storage_limit_bytes),
            vaults: Quota::new(raw.vaults_owned, raw.vaults_limit),
            devices: Quota::new(raw.devices, raw.devices_limit),
        })
    }
}

/// Something that a cleanup removes from a vault.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
pub struct Reclaimable {
    pub count: u64,
    pub bytes: u64,
}

/// What a cleanup of a vault frees.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct HistoryUsage {
    pub old_versions: Reclaimable,
    pub deleted_files: Reclaimable,
    #[serde(rename = "reclaimable_bytes")]
    pub bytes: u64,
    /// The moment that the numbers are of. A cleanup up to it takes nothing newer.
    pub as_of: String,
}

impl HistoryUsage {
    pub fn parse(json: &[u8]) -> Result<Self, WireError> {
        Ok(serde_json::from_slice(json)?)
    }
}

/// What one step of a cleanup did.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
pub struct Cleaned {
    pub freed_bytes: u64,
    pub has_more: bool,
}

impl Cleaned {
    pub fn parse(json: &[u8]) -> Result<Self, WireError> {
        Ok(serde_json::from_slice(json)?)
    }
}
