//! Three-way merges. Files that are not valid UTF-8 are never merged.

mod around;
mod diff;
mod json;
mod lines;
mod markdown;
mod markers;
mod start;
mod text_edits;

pub use around::{MergedAround, merge_around_conflicts, take_decisions};
pub use json::{InvalidJson, merge_json};
pub use markdown::{merge_additions, merge_all_additions, merge_into_older, merge_markdown};
pub use markers::{
    AmbiguousMarkers, ConflictSide, conflict_markers, has_conflict_markers, take_conflict_side,
};
pub use start::{LastWord, common_start, continues, words};
pub use text_edits::text_edits;

use std::{borrow::Cow, str};

language::translations!();

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Merge<'a> {
    Clean(Cow<'a, [u8]>),
    /// The content holds both versions of each contested part between conflict markers, or only the
    /// local file when a version is not text.
    Conflict(Vec<u8>),
}

/// Merges one file the way its kind allows. A file that is not mergeable text keeps the local
/// version, and text without a known ancestor becomes a conflict.
pub fn merge_file<'a>(
    path: &str,
    ancestor: Option<&[u8]>,
    local: &'a [u8],
    remote: &'a [u8],
) -> Merge<'a> {
    let is_markdown = is_markdown(path);
    if !is_mergeable(path) {
        return Merge::Clean(Cow::Borrowed(local));
    }
    let is_text = |content: &[u8]| str::from_utf8(content).is_ok();
    if !is_text(local) || !is_text(remote) {
        return Merge::Conflict(local.to_vec());
    }
    let Some(ancestor) = ancestor.filter(|ancestor| is_text(ancestor)) else {
        return Merge::Conflict(conflict_markers(local, remote));
    };
    if is_markdown {
        return merge_markdown(ancestor, local, remote);
    }
    match merge_json(ancestor, local, remote) {
        Ok(content) => Merge::Clean(Cow::Owned(content)),
        Err(InvalidJson) => Merge::Conflict(conflict_markers(local, remote)),
    }
}

/// Whether [`merge_file`] can combine two versions of a file instead of keeping the local one.
pub fn is_mergeable(path: &str) -> bool {
    is_markdown(path) || is_json_config(path)
}

fn is_markdown(path: &str) -> bool {
    let path = path.to_lowercase();
    path.ends_with(".md") || path.ends_with(".markdown")
}

/// Whether the file is one of the JSON files in which the app keeps its state.
pub fn is_json_config(path: &str) -> bool {
    path.starts_with(".pitaya/") && path.ends_with(".json")
}
