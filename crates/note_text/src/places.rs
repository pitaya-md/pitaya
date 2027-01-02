//! The places in a vault that links name.

use std::ops::Range;

use markdown::Document;
use percent_encoding::percent_decode_str;

use crate::{LinkTarget, Subpath};

/// A file as a link names it, without the heading or the block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileLink {
    /// `[[name]]`
    Name(String),
    /// `[text](path)`, seen from the folder of the note. It has no percent codes any more.
    Path(String),
}

/// A place in the vault as a link names it.
pub struct LinkedPlace {
    /// `None` when the link points into its own note.
    pub file: Option<FileLink>,
    pub subpath: Option<Subpath>,
}

impl LinkedPlace {
    /// `None` for a link that leads out of the vault, and for one to a tag or a footnote.
    pub fn read(target: &LinkTarget) -> Option<Self> {
        if !target.is_in_vault() {
            return None;
        }
        match target {
            LinkTarget::Note { name, subpath } => Some(Self {
                file: (!name.trim().is_empty()).then(|| FileLink::Name(name.clone())),
                subpath: subpath.clone(),
            }),
            LinkTarget::Destination(address) => {
                let decode = |text: &str| percent_decode_str(text).decode_utf8_lossy().into_owned();
                let (path, fragment) = match address.split_once('#') {
                    Some((path, fragment)) => (path, Some(fragment)),
                    None => (&**address, None),
                };
                let path = decode(path);
                Some(Self {
                    file: (!path.trim().is_empty()).then_some(FileLink::Path(path)),
                    subpath: fragment.map(|fragment| match fragment.strip_prefix('^') {
                        Some(block) => Subpath::Block(decode(block)),
                        None => Subpath::Heading(decode(fragment)),
                    }),
                })
            }
            LinkTarget::Tag(_) | LinkTarget::Footnote { .. } => None,
        }
    }
}

/// The place that `subpath` names in a note.
pub fn find_place(text: &str, subpath: &Subpath) -> Option<Range<usize>> {
    let start = find_section(text, subpath)?.start;
    Some(start..start)
}

/// All that `subpath` names in a note: a heading with the text below it, or a block.
pub fn find_section(text: &str, subpath: &Subpath) -> Option<Range<usize>> {
    let document = Document::parse(text).ok()?;
    match subpath {
        Subpath::Heading(heading) => {
            // `#One#Two` is a heading below another one.
            let heading = heading.rsplit('#').next().unwrap_or(heading).trim();
            let is_equal = |known: &str| known.trim().to_lowercase() == heading.to_lowercase();
            let slug = slug(heading);
            let find = |matches: &dyn Fn(&str) -> bool| {
                let mut headings = document.headings();
                headings.find(|heading| matches(&text[heading.resolve(heading.text)]))
            };
            let found = find(&is_equal).or_else(|| {
                let is_like = |known: &str| !slug.is_empty() && self::slug(known) == slug;
                find(&is_like)
            })?;
            let start = found.resolve(found.span).start;
            let mut next = document.headings();
            let next = next
                .find(|next| next.level <= found.level && next.resolve(next.span).start > start);
            Some(start..next.map_or(text.len(), |next| next.resolve(next.span).start))
        }
        Subpath::Block(id) => {
            let mut blocks = document.block_ids();
            let block = blocks.find(|block| text[block.id.clone()].eq_ignore_ascii_case(id))?;
            Some(block.target)
        }
    }
}

/// A heading as Markdown links write it: `Next steps!` is `next-steps`.
fn slug(heading: &str) -> String {
    let words = heading.split(|letter: char| !letter.is_alphanumeric());
    let words: Vec<_> = words.filter(|word| !word.is_empty()).collect();
    words.join("-").to_lowercase()
}
