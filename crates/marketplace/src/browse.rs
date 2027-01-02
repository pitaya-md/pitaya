use std::cmp::Reverse;

use language::{Text, tr};

use crate::{Catalog, Entry, EntryId, Kind};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sort {
    #[default]
    Downloads,
    Recent,
    Name,
}

impl Sort {
    pub const ALL: [Self; 3] = [Self::Downloads, Self::Recent, Self::Name];

    pub const fn label(self) -> Text {
        match self {
            Self::Downloads => tr!("Most Downloaded"),
            Self::Recent => tr!("Recently Updated"),
            Self::Name => tr!("Name"),
        }
    }
}

/// What a person looks for in the catalog.
#[derive(Clone, Debug)]
pub struct Browse<'a> {
    pub kind: Kind,
    pub query: &'a str,
    pub sort: Sort,
    /// What the vault has. It shows also when the marketplace does not have it.
    pub installed: &'a [Entry],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroupKind {
    Updates,
    Installed,
    Available,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Group<'a> {
    pub kind: GroupKind,
    pub entries: Vec<&'a Entry>,
}

impl Catalog {
    /// The entries that a person can see, without empty groups. `installed` returns the version of
    /// what is installed. What the marketplace removed shows only where it is installed.
    pub fn browse<'a>(
        &'a self,
        browse: &Browse<'a>,
        installed: impl Fn(&EntryId) -> Option<String>,
    ) -> Vec<Group<'a>> {
        let mut entries: Vec<_> = self
            .entries(browse.kind)
            .chain(browse.installed.iter().filter(|entry| {
                entry.kind == browse.kind && self.entry(entry.kind, &entry.id).is_none()
            }))
            .filter(|entry| entry.matches(browse.query))
            .collect();
        entries.sort_by_cached_key(|entry| entry.name.to_lowercase());
        match browse.sort {
            Sort::Name => {}
            Sort::Downloads => {
                entries.sort_by_key(|entry| Reverse(entry.listing.as_ref().map(|it| it.downloads)));
            }
            Sort::Recent => {
                entries
                    .sort_by_key(|entry| Reverse(entry.listing.as_ref().map(|it| it.published_at)));
            }
        }
        let mut groups = [
            GroupKind::Updates,
            GroupKind::Installed,
            GroupKind::Available,
        ]
        .map(|kind| Group {
            kind,
            entries: Vec::new(),
        });
        for entry in entries {
            let is_removed = || {
                let mut blocked = self.blocked(entry);
                blocked.any(|blocked| blocked.versions.is_none())
            };
            let group = match installed(&entry.id) {
                Some(version) if self.update(entry, &version).is_some() => 0,
                Some(_) => 1,
                None if is_removed() => continue,
                None => 2,
            };
            groups[group].entries.push(entry);
        }
        let groups = groups.into_iter();
        groups.filter(|group| !group.entries.is_empty()).collect()
    }
}
