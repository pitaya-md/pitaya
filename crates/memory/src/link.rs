//! Links between memories, as their notes have them.

use std::borrow::Cow;

use vault::VaultPath;

use crate::{MemoryNote, Status};

/// Whether a link, written as `Name`, `Folder/Name.md` or `[[Name#Heading|text]]`, names the note.
pub(crate) fn names(link: &str, path: &VaultPath) -> bool {
    let target = target(link).to_lowercase();
    let path = without_extension(path.as_str()).to_lowercase();
    !target.is_empty()
        && path
            .strip_suffix(&target)
            .is_some_and(|folder| folder.is_empty() || folder.ends_with('/'))
}

/// With letters composed as in a [`VaultPath`].
fn target(link: &str) -> Cow<'_, str> {
    let link = link.trim().trim_start_matches("[[").trim_end_matches("]]");
    let target = without_extension(link.split(['#', '|']).next().unwrap_or_default().trim());
    match VaultPath::parse(target) {
        Ok(path) if !target.is_ascii() => path.as_str().to_owned().into(),
        _ => target.into(),
    }
}

fn without_extension(path: &str) -> &str {
    path.strip_suffix(".md").unwrap_or(path)
}

/// Two active memories of which an agent could not tell which one is true, by their place in the
/// list: the one that says so and the one that it names. A link that leads to no active memory, or to
/// more than one, is in no pair.
pub(crate) fn doubts(memories: &[(&VaultPath, &MemoryNote)]) -> Vec<(usize, usize)> {
    let is_active = |index: usize| memories[index].1.status == Status::Active;
    let mut pairs = Vec::new();
    for new in (0..memories.len()).filter(|index| is_active(*index)) {
        for link in &memories[new].1.disagrees_with {
            let Some(old) = destination(link, memories) else {
                continue;
            };
            let is_known = pairs.contains(&(new, old)) || pairs.contains(&(old, new));
            if is_active(old) && memories[old].1.id != memories[new].1.id && !is_known {
                pairs.push((new, old));
            }
        }
    }
    pairs
}

/// The only memory that the link names, or the one whose whole path it has.
fn destination(link: &str, memories: &[(&VaultPath, &MemoryNote)]) -> Option<usize> {
    let named = (0..memories.len()).filter(|index| names(link, memories[*index].0));
    let named: Vec<_> = named.collect();
    if let [only] = named[..] {
        return Some(only);
    }
    let parts = target(link).split('/').count();
    let is_whole = |index: &usize| memories[*index].0.components().count() == parts;
    named.into_iter().find(is_whole)
}
