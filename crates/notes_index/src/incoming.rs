use std::collections::HashMap;

use markdown::{Document, Patch};
use properties::CollationError;
use vault::{PathError, VaultPath};

use crate::{
    LinkSyntax, Snapshot, UnwritableLink,
    extract::{body_links, properties_of, visit_strings, with_property_links},
    relink::{FilesChange, Place, Relinking},
    target::Target,
};

/// The links of notes that come from another vault into this one.
pub struct IncomingLinks {
    /// Where each file goes, by its path in the other vault.
    places: HashMap<VaultPath, VaultPath>,
    change: FilesChange,
}

impl IncomingLinks {
    /// `files` are all files of the other vault, each with its path there and the one here.
    pub fn new<'a>(
        vault: &Snapshot,
        files: impl IntoIterator<Item = (&'a VaultPath, &'a VaultPath)>,
    ) -> Result<Self, IncomingError> {
        let mut before = Snapshot::new()?;
        let mut after = vault.clone();
        let mut places = HashMap::new();
        for (file, place) in files {
            let id = after.add_file(place);
            before.add_file_as(id, file);
            places.insert(file.clone(), place.clone());
        }
        Ok(Self {
            places,
            change: FilesChange { before, after },
        })
    }

    /// Where a file of the other vault goes in this one.
    pub fn place(&self, file: &VaultPath) -> Option<&VaultPath> {
        self.places.get(file)
    }

    /// The shortest text for `[[text]]` that leads to an incoming file, as [`Snapshot::link_text`]
    /// gives it once the file is in this vault. `file` has its path in the other vault.
    pub fn link_text(&self, file: &VaultPath) -> Option<String> {
        self.change.after.link_text(self.place(file)?)
    }

    /// The incoming files that are not notes and that `text` has links to, by their paths in the
    /// other vault. `text` is that of `note` as this vault gets it.
    pub fn attachments(&self, note: &VaultPath, text: &str) -> Vec<VaultPath> {
        let (Some(place), Ok(document)) = (self.place(note), Document::parse(text)) else {
            return Vec::new();
        };
        let mut found = Vec::new();
        let mut add = |syntax: LinkSyntax, target: &str| {
            let FilesChange { before, after } = &self.change;
            let target = Target::of(syntax, target, place);
            let file = target.and_then(|target| before.file(after.resolve(&target)?.file));
            if let Some(file) = file.filter(|file| !file.path.is_markdown()) {
                found.push(file.path.clone());
            }
        };
        for property in properties_of(document.frontmatter()) {
            visit_strings(&property.value, &mut |text| {
                with_property_links(text, |links| {
                    links.iter().for_each(|link| add(link.syntax, &link.target));
                });
            });
        }
        for link in body_links(&document, text) {
            add(link.syntax, &link.target);
        }
        found.sort_unstable();
        found.dedup();
        found
    }

    /// The change to a note after which its links lead in this vault where they led in the other
    /// one, with the links for which that failed.
    pub fn patch(&self, note: &VaultPath, text: &str) -> (Patch, Vec<UnwritableLink>) {
        let after = self.place(note).unwrap_or(note);
        let place = Place {
            before: note,
            after,
        };
        // A clone of a snapshot shares everything with it.
        Relinking::Files(Box::new(self.change.clone())).patch(text, place)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum IncomingError {
    #[error(transparent)]
    Collation(#[from] CollationError),
    #[error(transparent)]
    Path(#[from] PathError),
}
