use std::{collections::BTreeMap, thread};

use jiff::Timestamp;
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::Value;
use thiserror::Error;
use url::Url;

use crate::{Entry, EntryId, Kind, Web, WebError, is_newer, version::plain};

const REGISTRY: &str = "https://raw.githubusercontent.com/pitaya-md/registry";
const MAX_LIST: u64 = 16 * 1024 * 1024;

/// Everything that the registry says, as of one moment.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Catalog {
    entries: Vec<Entry>,
    stats: AllStats,
    verified: Vec<Named>,
    /// `None` when the list could not be read. Nothing is installed without it.
    blocked: Option<Vec<Blocked>>,
}

/// What the registry counts and checks, from time to time.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Stats {
    pub downloads: u64,
    pub stars: u64,
    pub votes: u64,
    /// The version of the last release.
    pub latest: Option<String>,
    pub released_at: Option<Timestamp>,
    pub discussion: Option<Discussion>,
    pub audit: Option<Audit>,
}

/// Where people vote.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Discussion {
    pub url: Url,
}

/// What the automated review of the registry found.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Audit {
    pub status: AuditStatus,
    pub checked_tag: String,
    #[serde(default)]
    pub issues: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AuditStatus {
    Pass,
    Warn,
    Fail,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct AllStats {
    plugins: BTreeMap<String, Stats>,
    themes: BTreeMap<String, Stats>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
struct Named {
    kind: Kind,
    id: String,
}

/// Something that the registry took back.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Blocked {
    kind: Kind,
    id: String,
    pub reason: String,
    /// `None` stands for all versions.
    pub versions: Option<Vec<String>>,
}

impl Blocked {
    fn has(&self, version: &str) -> bool {
        self.versions.as_ref().is_none_or(|versions| {
            let mut versions = versions.iter();
            versions.any(|blocked| plain(blocked) == plain(version))
        })
    }
}

/// Why nothing is installed.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum Refusal {
    #[error(
        "The list of blocked plugins and themes could not be read, so nothing is installed or \
         updated. Check your connection and try again."
    )]
    NoBlockList,
    #[error("{name} was removed from the marketplace: {reason}")]
    Removed { name: String, reason: String },
    #[error("{name} {version} was taken back by the marketplace: {reason}")]
    Version {
        name: String,
        version: String,
        reason: String,
    },
}

impl Catalog {
    /// Reads the registry. Only the two lists of entries have to be there.
    pub fn fetch(web: &dyn Web) -> Result<Self, WebError> {
        thread::scope(|scope| {
            let plugins = scope.spawn(|| values(web, "main/plugins.json"));
            let themes = scope.spawn(|| values(web, "main/themes.json"));
            let stats = scope.spawn(|| optional(web, "data/stats.json", AllStats::read));
            let verified = scope.spawn(|| optional(web, "main/verified.json", known));
            let blocked = optional(web, "main/blocked.json", all_known);
            let mut entries = Vec::new();
            for (kind, values) in [(Kind::Plugin, plugins), (Kind::Theme, themes)] {
                let values = values.join().unwrap_or_else(|panic| {
                    std::panic::resume_unwind(panic);
                })?;
                entries.extend(values.iter().filter_map(|value| Entry::read(kind, value)));
            }
            Ok(Self {
                entries,
                stats: stats.join().ok().flatten().unwrap_or_default(),
                verified: verified.join().ok().flatten().unwrap_or_default(),
                blocked,
            })
        })
    }

    pub fn entries(&self, kind: Kind) -> impl Iterator<Item = &Entry> {
        self.entries.iter().filter(move |entry| entry.kind == kind)
    }

    pub fn entry(&self, kind: Kind, id: &EntryId) -> Option<&Entry> {
        self.entries(kind).find(|entry| entry.id == *id)
    }

    pub fn stats(&self, entry: &Entry) -> Option<&Stats> {
        let stats = match entry.kind {
            Kind::Plugin => &self.stats.plugins,
            Kind::Theme => &self.stats.themes,
        };
        stats.get(entry.id.as_str())
    }

    pub fn is_verified(&self, entry: &Entry) -> bool {
        let mut verified = self.verified.iter();
        verified.any(|known| known.kind == entry.kind && known.id == entry.id.as_str())
    }

    /// Everything that the registry took back of an entry. It can have several reasons.
    pub fn blocked(&self, entry: &Entry) -> impl Iterator<Item = &Blocked> {
        let blocked = self.blocked.iter().flatten();
        blocked.filter(|known| known.kind == entry.kind && known.id == entry.id.as_str())
    }

    /// Whether the registry lets people install an entry, or one version of it.
    pub fn check(&self, entry: &Entry, version: Option<&str>) -> Result<(), Refusal> {
        if self.blocked.is_none() {
            return Err(Refusal::NoBlockList);
        }
        let name = entry.name.clone();
        let mut blocked = self.blocked(entry);
        if let Some(blocked) = blocked.find(|blocked| blocked.versions.is_none()) {
            let reason = blocked.reason.clone();
            return Err(Refusal::Removed { name, reason });
        }
        let Some(version) = version else {
            return Ok(());
        };
        match self.blocked(entry).find(|blocked| blocked.has(version)) {
            Some(blocked) => Err(Refusal::Version {
                name,
                version: plain(version).to_owned(),
                reason: blocked.reason.clone(),
            }),
            None => Ok(()),
        }
    }

    /// The version that an installed entry can be updated to.
    pub fn update(&self, entry: &Entry, installed: &str) -> Option<&str> {
        entry.repository.as_ref()?;
        let latest = plain(self.stats(entry)?.latest.as_deref()?);
        let is_update = is_newer(latest, installed) && self.check(entry, Some(latest)).is_ok();
        is_update.then_some(latest)
    }
}

impl AllStats {
    fn read(value: Value) -> Option<Self> {
        let read = |field: &str| {
            let stats = value.get(field)?.as_object()?.iter();
            let stats = stats.filter_map(|(id, stats)| {
                let stats = Stats::deserialize(stats)
                    .inspect_err(|error| log::warn!("the numbers of {id} are not valid: {error}"));
                Some((id.clone(), stats.ok()?))
            });
            Some(stats.collect())
        };
        Some(Self {
            plugins: read("plugins")?,
            themes: read("themes")?,
        })
    }
}

fn read(web: &dyn Web, file: &str) -> Result<Value, WebError> {
    let address = format!("{REGISTRY}/{file}");
    let address = Url::parse(&address).unwrap_or_else(|error| {
        unreachable!("{address} is an address: {error}");
    });
    let bytes = web.get(&address, MAX_LIST)?;
    serde_json::from_slice(&bytes).map_err(|error| WebError::Failed(address, error.to_string()))
}

fn values(web: &dyn Web, file: &str) -> Result<Vec<Value>, WebError> {
    Ok(match read(web, file)? {
        Value::Array(values) => values,
        _ => Vec::new(),
    })
}

fn optional<T>(web: &dyn Web, file: &str, parse: fn(Value) -> Option<T>) -> Option<T> {
    let value = read(web, file).inspect_err(|error| log::warn!("the marketplace: {error}"));
    let parsed = parse(value.ok()?);
    if parsed.is_none() {
        log::warn!("{file} of the marketplace is not valid");
    }
    parsed
}

fn known<T: DeserializeOwned>(value: Value) -> Option<Vec<T>> {
    let values = value.as_array()?.iter();
    Some(
        values
            .filter_map(|value| T::deserialize(value).ok())
            .collect(),
    )
}

/// Nothing, if one of them is not valid. What is blocked must not get through because of a mistake
/// in the list.
fn all_known<T: DeserializeOwned>(value: Value) -> Option<Vec<T>> {
    serde_json::from_value(value).ok()
}
