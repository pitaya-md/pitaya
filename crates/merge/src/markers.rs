use language::tr;
use thiserror::Error;

use super::lines::Lines;

const LOCAL_MARKER: &[u8] = b"<<<<<<< LOCAL\n";
const SEPARATOR: &[u8] = b"=======\n";
const REMOTE_MARKER: &[u8] = b">>>>>>> REMOTE\n";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConflictSide {
    Local,
    Remote,
}

/// A side of the conflict contains a line that looks like a marker, such as the `=======` underline
/// of a Markdown heading, so nobody can tell where that side ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
#[error("{}", tr!("the text inside the conflict looks like a conflict marker"))]
pub struct AmbiguousMarkers;

pub fn conflict_markers(local: &[u8], remote: &[u8]) -> Vec<u8> {
    let markers = LOCAL_MARKER.len() + SEPARATOR.len() + REMOTE_MARKER.len();
    let mut text = Vec::with_capacity(local.len() + remote.len() + markers + 2);
    push_conflict(&mut text, local, remote);
    text
}

pub(super) fn push_conflict(text: &mut Vec<u8>, local: &[u8], remote: &[u8]) {
    text.extend_from_slice(LOCAL_MARKER);
    text.extend_from_slice(local);
    push_line_end(text);
    text.extend_from_slice(SEPARATOR);
    text.extend_from_slice(remote);
    push_line_end(text);
    text.extend_from_slice(REMOTE_MARKER);
}

pub(super) fn push_line_end(text: &mut Vec<u8>) {
    if text.last().is_some_and(|&byte| byte != b'\n') {
        text.push(b'\n');
    }
}

pub fn has_conflict_markers(text: &[u8]) -> bool {
    Lines::new(text)
        .iter()
        .any(|line| Marker::of(line) == Some(Marker::Local))
}

/// Keeps one side of every conflict and everything outside of them. Text whose last conflict never
/// ends comes back unchanged.
pub fn take_conflict_side(text: &[u8], side: ConflictSide) -> Result<Vec<u8>, AmbiguousMarkers> {
    let mut kept = Vec::with_capacity(text.len());
    let mut section = None;
    for line in Lines::new(text).iter() {
        section = match (section, Marker::of(line)) {
            (None, Some(Marker::Local)) => Some(ConflictSide::Local),
            (Some(ConflictSide::Local), Some(Marker::Separator)) => Some(ConflictSide::Remote),
            (Some(ConflictSide::Remote), Some(Marker::Remote)) => None,
            (Some(_), Some(_)) | (None, Some(Marker::Remote)) => return Err(AmbiguousMarkers),
            (None, _) => {
                kept.extend_from_slice(line);
                None
            }
            (Some(current), None) => {
                if current == side {
                    kept.extend_from_slice(line);
                }
                Some(current)
            }
        };
    }
    Ok(match section {
        None => kept,
        Some(_) => text.to_vec(),
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Marker {
    Local,
    Separator,
    Remote,
}

impl Marker {
    pub(super) fn of(line: &[u8]) -> Option<Self> {
        // Another program may have saved the file with the line ends of Windows.
        let line = line.strip_suffix(b"\n").unwrap_or(line);
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        let is = |marker: &[u8]| line == marker.trim_ascii_end();
        if is(LOCAL_MARKER) {
            Some(Self::Local)
        } else if is(SEPARATOR) {
            Some(Self::Separator)
        } else if is(REMOTE_MARKER) {
            Some(Self::Remote)
        } else {
            None
        }
    }
}
