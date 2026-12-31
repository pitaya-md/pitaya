use crate::{links::Destinations, page::LinkTarget};
use hayro::hayro_syntax::object::{Dict, ObjectIdentifier, String as PdfString};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

/// The most entries that are read. A damaged outline can be a ring, and one from outside endless.
const MAX_ENTRIES: usize = 10_000;
const MAX_DEPTH: usize = 32;
/// The longest title, in characters.
const MAX_TITLE: usize = 300;

/// One line of the table of contents that a file brings along.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OutlineEntry {
    /// On one line.
    pub title: String,
    /// How many entries hold this one. It is at most one more than that of the entry before.
    pub depth: usize,
    /// Whether the file wants the entries below this one to show from the start.
    pub is_open: bool,
    /// `None` when it leads nowhere that the app may open.
    pub target: Option<LinkTarget>,
}

/// The entries in the order in which they show.
pub(crate) fn read(destinations: &Destinations) -> Vec<OutlineEntry> {
    let mut entries = Vec::new();
    let mut seen = HashSet::<ObjectIdentifier>::new();
    let Some(outline) = destinations.outline() else {
        return entries;
    };
    let mut to_read = Vec::from_iter(outline.get::<Dict>("First").map(|first| (first, 0)));
    while let Some((item, depth)) = to_read.pop() {
        if item.obj_id().is_some_and(|id| !seen.insert(id)) {
            continue;
        }
        if entries.len() == MAX_ENTRIES {
            break;
        }
        entries.push(OutlineEntry {
            title: item
                .get::<PdfString>("Title")
                .map_or_else(String::new, |title| line(&title)),
            depth,
            is_open: item.get::<i32>("Count").is_some_and(|count| count > 0),
            target: destinations.target(&item),
        });
        to_read.extend(item.get::<Dict>("Next").map(|next| (next, depth)));
        if depth < MAX_DEPTH {
            to_read.extend(item.get::<Dict>("First").map(|first| (first, depth + 1)));
        }
    }
    entries
}

/// Whether the entries hold each other in a way that makes sense, and lead to one of `pages`.
pub(crate) fn is_valid(entries: &[OutlineEntry], pages: usize) -> bool {
    let mut deepest = 0;
    entries.len() <= MAX_ENTRIES
        && entries.iter().all(|entry| {
            let fits = entry.depth <= deepest;
            deepest = entry.depth + 1;
            fits && match entry.target {
                Some(LinkTarget::Page { index, .. }) => index < pages,
                Some(LinkTarget::Web(_)) | None => true,
            }
        })
}

fn line(title: &PdfString) -> String {
    let text = decode(title.as_bytes());
    let words = text.split(|letter: char| letter.is_whitespace() || letter.is_control());
    let words: Vec<_> = words.filter(|word| !word.is_empty()).collect();
    words.join(" ").chars().take(MAX_TITLE).collect()
}

fn decode(bytes: &[u8]) -> String {
    match bytes {
        [0xfe, 0xff, text @ ..] => utf16(text, u16::from_be_bytes),
        [0xff, 0xfe, text @ ..] => utf16(text, u16::from_le_bytes),
        [0xef, 0xbb, 0xbf, text @ ..] => String::from_utf8_lossy(text).into_owned(),
        text => text.iter().map(|byte| letter(*byte)).collect(),
    }
}

fn utf16(bytes: &[u8], unit: fn([u8; 2]) -> u16) -> String {
    let units = bytes.as_chunks().0.iter().map(|pair| unit(*pair));
    let letters = char::decode_utf16(units);
    letters
        .map(|letter| letter.unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect()
}

/// A letter in PDFDocEncoding, which is Latin-1 but for these.
fn letter(byte: u8) -> char {
    const FROM_18: [char; 8] = ['˘', 'ˇ', 'ˆ', '˙', '˝', '˛', '˚', '˜'];
    const FROM_80: [char; 33] = [
        '•', '†', '‡', '…', '—', '–', 'ƒ', '⁄', '‹', '›', '−', '‰', '„', '“', '”', '‘', '’', '‚',
        '™', 'ﬁ', 'ﬂ', 'Ł', 'Œ', 'Š', 'Ÿ', 'Ž', 'ı', 'ł', 'œ', 'š', 'ž', ' ', '€',
    ];
    match byte {
        0x18..=0x1f => FROM_18[usize::from(byte - 0x18)],
        0x80..=0xa0 => FROM_80[usize::from(byte - 0x80)],
        _ => char::from(byte),
    }
}
