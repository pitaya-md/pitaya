use language::tr;
use std::{fs, io, path::Path};

use serde::Deserialize;
use serde_json::Value;
use thiserror::Error;
use url::Url;

use crate::{Entry, EntryId, Kind, Listing, Web, WebError, is_newer, version::plain};

const LISTS: &str = "https://raw.githubusercontent.com/pitaya-md/marketplace/catalog";
const ITEMS: &str = "catalog.json";
const BLOCKS: &str = "blocks.json";
const FORMAT: u32 = 1;
const MAX_LIST: u64 = 16 * 1024 * 1024;

/// Everything that the marketplace says, as of one moment.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Catalog {
    entries: Vec<Entry>,
    /// `None` when the list could not be read. Nothing is installed without it.
    blocks: Option<Blocks>,
}

/// What the marketplace took back.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Blocks(Vec<Blocked>);

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Blocked {
    pub id: String,
    pub reason: String,
    /// `None` stands for all versions.
    pub versions: Option<Vec<String>>,
}

impl Blocked {
    pub fn has(&self, version: &str) -> bool {
        self.versions.as_ref().is_none_or(|versions| {
            let mut versions = versions.iter();
            versions.any(|blocked| plain(blocked) == plain(version))
        })
    }
}

#[derive(Debug, Error)]
pub enum ListError {
    #[error(transparent)]
    Web(#[from] WebError),
    #[error("{}", tr!("This version of Pitaya cannot read the marketplace. Update Pitaya and try \
                       again."))]
    Format,
    #[error("{}", tr!("the list of the marketplace is not valid: {error}", error = .0))]
    Invalid(#[from] serde_json::Error),
    #[error("{}", tr!("the last list of the marketplace cannot be read: {error}", error = .0))]
    Saved(#[from] io::Error),
}

/// Why something is not installed.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum Refusal {
    #[error(
        "{}", tr!("The list of blocked plugins and themes could not be read, so nothing is \
                   installed or updated. Check your connection and try again."))]
    NoBlockList,
    #[error("{}", tr!("The marketplace does not have {name}", name = .0))]
    NotListed(String),
    #[error("{}", tr!("The author of {name} took it down. Where it is installed, it keeps \
                       working.", name = .0))]
    Unavailable(String),
    #[error("{}", tr!("{name} was removed from the marketplace: {reason}"))]
    Removed { name: String, reason: String },
    #[error("{}", tr!("{name} {version} was taken back by the marketplace: {reason}"))]
    Version {
        name: String,
        version: String,
        reason: String,
    },
}

impl Blocks {
    /// Reads the list from the web, and keeps it in `folder` for the time without a connection.
    pub fn fetch(web: &dyn Web, folder: &Path) -> Result<Self, ListError> {
        let source = web.get(&address(BLOCKS), MAX_LIST)?;
        let blocks = Self::parse(&source)?;
        save(folder, BLOCKS, &source);
        Ok(blocks)
    }

    /// The last list that `fetch` kept.
    pub fn saved(folder: &Path) -> Result<Self, ListError> {
        Self::parse(&fs::read(folder.join(BLOCKS))?)
    }

    /// Nothing, if one of them is not valid. What is blocked must not get through because of a
    /// mistake in the list.
    fn parse(source: &[u8]) -> Result<Self, ListError> {
        #[derive(Deserialize)]
        struct File {
            blocks: Vec<Blocked>,
        }
        let file: File = serde_json::from_value(in_format(source)?)?;
        Ok(Self(file.blocks))
    }

    pub fn iter(&self) -> impl Iterator<Item = &Blocked> {
        self.0.iter()
    }

    /// Why a version of a plugin or theme was taken back.
    pub fn reason(&self, id: &str, version: &str) -> Option<&str> {
        let mut blocked = self.iter();
        let found = blocked.find(|blocked| blocked.id == id && blocked.has(version));
        found.map(|blocked| blocked.reason.as_str())
    }

    /// Everything that was taken back of an item. It can have several reasons.
    fn of<'a>(&'a self, id: &'a EntryId) -> impl Iterator<Item = &'a Blocked> {
        self.iter().filter(|blocked| blocked.id == id.as_str())
    }

    /// Whether people may have this version of an entry.
    pub(crate) fn check(&self, entry: &Entry, version: &str) -> Result<(), Refusal> {
        let name = entry.name.clone();
        let mut all = self.of(&entry.id);
        if let Some(blocked) = all.find(|blocked| blocked.versions.is_none()) {
            let reason = blocked.reason.clone();
            return Err(Refusal::Removed { name, reason });
        }
        match self.of(&entry.id).find(|blocked| blocked.has(version)) {
            Some(blocked) => Err(Refusal::Version {
                name,
                version: plain(version).to_owned(),
                reason: blocked.reason.clone(),
            }),
            None => Ok(()),
        }
    }
}

impl Entry {
    /// What an app can install of it now.
    pub(crate) fn available(&self) -> Result<&Listing, Refusal> {
        let listing = self.listing.as_ref();
        let listing = listing.ok_or_else(|| Refusal::NotListed(self.name.clone()))?;
        if listing.is_available {
            Ok(listing)
        } else {
            Err(Refusal::Unavailable(self.name.clone()))
        }
    }
}

impl Catalog {
    /// Reads the lists from the web, and keeps them in `folder`. Only the one of items has to be there.
    pub fn fetch(web: &dyn Web, folder: &Path) -> Result<Self, ListError> {
        let source = web.get(&address(ITEMS), MAX_LIST)?;
        let entries = entries(&source)?;
        save(folder, ITEMS, &source);
        let blocks = Blocks::fetch(web, folder)
            .inspect_err(|error| log::warn!("the blocks of the marketplace: {error}"));
        Ok(Self {
            entries,
            blocks: blocks.ok(),
        })
    }

    /// The lists as they were the last time.
    pub fn saved(folder: &Path) -> Result<Self, ListError> {
        Ok(Self {
            entries: entries(&fs::read(folder.join(ITEMS))?)?,
            blocks: Blocks::saved(folder).ok(),
        })
    }

    pub fn entries(&self, kind: Kind) -> impl Iterator<Item = &Entry> {
        self.entries.iter().filter(move |entry| entry.kind == kind)
    }

    pub fn entry(&self, kind: Kind, id: &EntryId) -> Option<&Entry> {
        self.entries(kind).find(|entry| entry.id == *id)
    }

    pub fn blocks(&self) -> Option<&Blocks> {
        self.blocks.as_ref()
    }

    pub fn blocked<'a>(&'a self, entry: &'a Entry) -> impl Iterator<Item = &'a Blocked> {
        let blocks = self.blocks.iter();
        blocks.flat_map(|blocks| blocks.of(&entry.id))
    }

    /// Whether people may have this version of an entry.
    pub fn check(&self, entry: &Entry, version: &str) -> Result<(), Refusal> {
        let blocks = self.blocks.as_ref().ok_or(Refusal::NoBlockList)?;
        blocks.check(entry, version)
    }

    /// Whether the version in the list can be installed.
    pub fn check_listed(&self, entry: &Entry) -> Result<(), Refusal> {
        let listing = entry.listing.as_ref();
        self.check(entry, listing.map_or("", |listing| &listing.version))?;
        entry.available().map(|_| ())
    }

    /// The version that an installed entry can be updated to.
    pub fn update<'a>(&self, entry: &'a Entry, installed: &str) -> Option<&'a str> {
        let latest = &entry.listing.as_ref()?.version;
        let is_update = is_newer(latest, installed) && self.check_listed(entry).is_ok();
        is_update.then_some(latest)
    }
}

fn entries(source: &[u8]) -> Result<Vec<Entry>, ListError> {
    #[derive(Deserialize)]
    struct File {
        items: Vec<Value>,
    }
    let file: File = serde_json::from_value(in_format(source)?)?;
    Ok(file.items.iter().filter_map(Entry::read).collect())
}

fn in_format(source: &[u8]) -> Result<Value, ListError> {
    let file: Value = serde_json::from_slice(source)?;
    match file.get("format").and_then(Value::as_u64) {
        Some(format) if format == u64::from(FORMAT) => Ok(file),
        _ => Err(ListError::Format),
    }
}

fn address(file: &str) -> Url {
    let address = format!("{LISTS}/{file}");
    Url::parse(&address).unwrap_or_else(|error| unreachable!("{address} is an address: {error}"))
}

/// Without it, the next start only waits for the web.
fn save(folder: &Path, name: &str, source: &[u8]) {
    let save = || {
        fs::create_dir_all(folder)?;
        let new = folder.join(format!("{name}.new"));
        fs::write(&new, source)?;
        fs::rename(new, folder.join(name))
    };
    if let Err(error) = save() {
        log::warn!("{name} of the marketplace was not kept: {error}");
    }
}
