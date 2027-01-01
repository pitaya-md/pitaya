use std::ops::Range;

use search::{CancelToken, Cancelled};
use vault::VaultPath;

use crate::{Snapshot, complete::file_label};

/// What a link that is being typed asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WantedLink<'a> {
    File(&'a str),
    Heading { note: &'a str, query: &'a str },
    Block { note: &'a str, query: &'a str },
}

/// A link to put where one is being typed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkSuggestion {
    /// The note or file that it leads to.
    pub path: VaultPath,
    pub label: String,
    /// The parts to highlight in the label.
    pub ranges: Vec<Range<usize>>,
    /// The folder of a file, or its path after an alias.
    pub detail: Option<String>,
    /// The whole link, with its brackets.
    pub link: String,
}

/// A heading to link to, with its level.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeadingLinkSuggestion {
    pub label: String,
    pub ranges: Vec<Range<usize>>,
    pub level: u8,
    pub link: String,
}

impl<'a> WantedLink<'a> {
    /// `target` is the text after `[[`. `None` in the text that shows instead of the target.
    pub fn of(target: &'a str) -> Option<Self> {
        if target.contains('|') {
            return None;
        }
        if let Some((note, query)) = target.split_once('^') {
            let note = note.strip_suffix('#').unwrap_or(note);
            return Some(Self::Block { note, query });
        }
        Some(match target.split_once('#') {
            Some((note, query)) => Self::Heading { note, query },
            None => Self::File(target),
        })
    }
}

impl Snapshot {
    /// Links to files for `[[query`. `recent` lists files to prefer, the most recent first.
    pub fn suggest_links(
        &self,
        query: &str,
        recent: &[VaultPath],
        limit: usize,
        cancel: &CancelToken,
    ) -> Result<Vec<LinkSuggestion>, Cancelled> {
        let files = self.suggest_files(query, recent, limit, cancel)?;
        let links = files.into_iter().filter_map(|file| {
            let target = self.link_text(file.path)?;
            let path = file_label(file.path);
            let suggestion = match file.alias {
                Some(alias) => LinkSuggestion {
                    path: file.path.clone(),
                    label: alias.to_owned(),
                    ranges: file.ranges,
                    detail: Some(path.to_owned()),
                    link: format!("[[{target}|{alias}]]"),
                },
                None => {
                    let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
                    LinkSuggestion {
                        path: file.path.clone(),
                        label: name.to_owned(),
                        ranges: within(file.ranges, path.len() - name.len()),
                        detail: (!folder.is_empty()).then(|| folder.to_owned()),
                        link: format!("[[{target}]]"),
                    }
                }
            };
            Some(suggestion)
        });
        Ok(links.collect())
    }

    /// Links to headings for `[[name#query`, where `name` leads to the note at `path`.
    pub fn suggest_heading_links(
        &self,
        name: &str,
        path: &VaultPath,
        query: &str,
        limit: usize,
        cancel: &CancelToken,
    ) -> Result<Vec<HeadingLinkSuggestion>, Cancelled> {
        let Some(note) = self.note(path) else {
            return Ok(Vec::new());
        };
        let headings = note.suggest_headings(query, limit, cancel)?.into_iter();
        let links = headings.map(|found| HeadingLinkSuggestion {
            label: found.heading.text.to_owned(),
            ranges: found.ranges,
            level: found.heading.level,
            link: format!("[[{name}#{}]]", heading_target(found.heading.text)),
        });
        Ok(links.collect())
    }
}

/// The ranges that are after `start`, counted from there.
fn within(ranges: Vec<Range<usize>>, start: usize) -> Vec<Range<usize>> {
    let ranges = ranges.into_iter().filter(|range| range.end > start);
    ranges
        .map(|range| range.start.saturating_sub(start)..range.end - start)
        .collect()
}

/// The text of a heading in a link, without what would end the link or name something else.
fn heading_target(heading: &str) -> String {
    let text = heading.replace(['#', '^', '|', '[', ']', '\\'], " ");
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}
