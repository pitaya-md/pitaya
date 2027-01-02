use std::mem;

use language::{Text, tr};
use rustc_hash::FxHashMap;
use serde::{Deserialize, Serialize};
use sync::{Access, AccessLevel, ContentHash, PathRule, UserId, wire::VaultOverview};
use sync_client::PublicLink;
use vault::VaultPath;
use workspace::moved_path;

/// Why a public page stops following its note until a person decides.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Hold {
    /// Whoever published the note is no longer a member of the vault.
    AuthorLeft,
    /// Fewer people can open the note than when it was last looked at.
    Limited,
}

impl Hold {
    pub fn reason(self) -> Text {
        match self {
            Self::AuthorLeft => {
                tr!("The person who published it is no longer a member of the vault")
            }
            Self::Limited => tr!("It is now in a place that only some members can open"),
        }
    }
}

/// What the people of this computer know of one link.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Standing {
    /// The place with limited access that the note was in.
    place: Option<String>,
    /// Whether someone wants the page although its author left.
    without_author: bool,
    /// Where the note was last. Missing in what an older version of the app wrote.
    #[serde(default)]
    note: Option<String>,
    /// What the note had when the app saw it last while its page followed here. A note with something
    /// else was changed while the app was closed.
    #[serde(default)]
    seen: Option<ContentHash>,
}

impl Standing {
    pub fn accepted(link: &PublicLink, overview: &VaultOverview) -> Self {
        Self {
            place: limited_place(overview, &link.path),
            without_author: missing_author(link, overview).is_some(),
            note: Some(link.path.clone()),
            seen: None,
        }
    }
}

/// By link.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub(crate) struct Standings(FxHashMap<String, Standing>);

impl Standings {
    pub fn read(text: Option<&str>) -> Self {
        let Some(text) = text else {
            return Self::default();
        };
        serde_json::from_str(text).unwrap_or_else(|error| {
            log::warn!("cannot read what was decided about the public links: {error}");
            Self::default()
        })
    }

    pub fn write(&self) -> String {
        serde_json::json!(self.0).to_string()
    }

    pub fn has(&self, link: &str) -> bool {
        self.0.contains_key(link)
    }

    pub fn insert(&mut self, link: &str, standing: Standing) {
        self.0.insert(link.to_owned(), standing);
    }

    pub fn seen(&self, link: &str) -> Option<ContentHash> {
        self.0.get(link)?.seen
    }

    /// Returns whether that is new.
    pub fn set_seen(&mut self, link: &str, seen: Option<ContentHash>) -> bool {
        let Some(standing) = self.0.get_mut(link) else {
            return false;
        };
        mem::replace(&mut standing.seen, seen) != seen
    }

    /// Forgets the links that are neither in `links` nor in `unchecked`.
    pub fn keep_only(&mut self, links: &[PublicLink], unchecked: &FxHashMap<String, VaultPath>) {
        self.0
            .retain(|id, _| unchecked.contains_key(id) || links.iter().any(|link| link.id == *id));
    }

    /// By link, the notes that were last in a place with limited access.
    pub fn limited_notes(&self) -> FxHashMap<String, VaultPath> {
        let notes = self.0.iter().filter_map(|(id, standing)| {
            standing.place.as_ref()?;
            let note = VaultPath::parse(standing.note.as_ref()?).ok()?;
            Some((id.clone(), note))
        });
        notes.collect()
    }

    /// Notes in `renamed` which places with limited access get another name with their folder. The
    /// server copies the rule there, but only where no other rule is.
    pub fn follow_move(
        &self,
        renamed: &mut FxHashMap<String, String>,
        (from, to): (&VaultPath, &VaultPath),
        overview: &VaultOverview,
    ) {
        for (id, standing) in &self.0 {
            let Some(place) = renamed.get(id).or(standing.place.as_ref()) else {
                continue;
            };
            let folder = place.strip_suffix('/');
            let folder = folder.and_then(|folder| VaultPath::parse(folder).ok());
            let Some(folder) = folder.and_then(|folder| moved_path(&folder, from, to)) else {
                continue;
            };
            let place = format!("{folder}/");
            if has_rule(overview, &place) {
                renamed.remove(id);
            } else {
                renamed.insert(id.clone(), place);
            }
        }
    }

    /// Whether someone has to decide about the page. A note that was limited before this computer
    /// knew of its link is where its author published it. `renamed` has the new names of places, by
    /// link.
    pub fn judge(
        &mut self,
        link: &PublicLink,
        overview: &VaultOverview,
        authors: &Authors,
        renamed: &mut FxHashMap<String, String>,
    ) -> Option<Hold> {
        let place = limited_place(overview, &link.path);
        let standing = self.0.entry(link.id.clone()).or_insert_with(|| Standing {
            place: place.clone(),
            without_author: false,
            note: None,
            seen: None,
        });
        standing.note = Some(link.path.clone());
        let author = missing_author(link, overview);
        if author.is_none_or(|author| authors.get(author) != Some(&false)) {
            standing.without_author = false;
        } else if !standing.without_author {
            return Some(Hold::AuthorLeft);
        }
        if let Some(place) = &place
            && standing.place.as_ref() != Some(place)
            && renamed.get(&link.id) != Some(place)
            && !has_same_readers(overview, standing.place.as_deref(), place)
        {
            return Some(Hold::Limited);
        }
        if renamed.get(&link.id) == place.as_ref() {
            renamed.remove(&link.id);
        }
        standing.place = place;
        None
    }
}

fn has_rule(overview: &VaultOverview, place: &str) -> bool {
    let own = match &overview.access {
        Access::Limited { rules, .. } => rules.as_slice(),
        Access::Full => &[],
    };
    let rules = &overview.rules;
    own.iter().any(|rule| rule.path == place)
        || rules.items.iter().any(|rule| rule.path == place)
        || rules.rejected.iter().any(|rejected| rejected.key == place)
}

/// Whether the rules of two folders let the same people in. Only who manages the vault can tell. The
/// rule of a renamed folder stays at its old name too.
fn has_same_readers(overview: &VaultOverview, old: Option<&str>, new: &str) -> bool {
    let rule = |path: &str| {
        let mut rules = overview.rules.items.iter();
        rules.find(|rule| rule.restricted && rule.path == path)
    };
    let readers = |rule: &PathRule| {
        let entries = rule.entries.iter();
        let readers = entries.filter(|entry| entry.level >= AccessLevel::View);
        let mut readers: Vec<_> = readers.map(|entry| entry.principal.clone()).collect();
        readers.sort_by_key(|principal| format!("{principal:?}"));
        readers.dedup();
        readers
    };
    match (old.and_then(rule), rule(new)) {
        (Some(old), Some(new)) => readers(old) == readers(new),
        _ => false,
    }
}

/// Of each author that the known list of members lacks, whether a list that is newer than the link
/// has them. Someone who just joined can publish before this computer hears of them.
pub(crate) type Authors = FxHashMap<UserId, bool>;

/// Whoever published the note, if the list of members is complete and lacks them.
pub(crate) fn missing_author<'a>(
    link: &'a PublicLink,
    overview: &VaultOverview,
) -> Option<&'a UserId> {
    let members = &overview.members;
    let is_complete = members.rejected.is_empty() && !members.items.is_empty();
    let author = link.created_by.as_ref().filter(|_| is_complete)?;
    let mut members = members.items.iter();
    (!members.any(|member| member.user_id == *author)).then_some(author)
}

/// The nearest folder around a note that only some members can open, or nothing but `""` for the note
/// itself, whose rule follows it to another name. Who does not manage the vault gets no rules, only
/// the places that have one.
pub(crate) fn limited_place(overview: &VaultOverview, path: &str) -> Option<String> {
    let covers = |rule: &&str| *rule == path || (rule.ends_with('/') && path.starts_with(*rule));
    let nearest = |rules: &mut dyn Iterator<Item = &str>| {
        let nearest = rules.filter(covers).max_by_key(|rule| rule.len());
        nearest.map(|rule| rule.strip_prefix(path).unwrap_or(rule).to_owned())
    };
    if let Access::Limited { rules, .. } = &overview.access {
        return nearest(&mut rules.iter().map(|rule| rule.path.as_str()));
    }
    let rules = &overview.rules;
    let restricted = rules.items.iter().filter(|rule| rule.restricted);
    let unread = rules.rejected.iter().map(|rejected| rejected.key.as_str());
    nearest(&mut restricted.map(|rule| rule.path.as_str()).chain(unread))
}
