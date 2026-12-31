use std::{ops::Range, rc::Rc};

use gpui::{App, Entity, Task, WeakEntity, Window};
use live_index::LiveIndex;
use markdown_ui::{Accept, NoteEditor, SuggestionSource, Suggestions, Typed};
use notes_index::{Snapshot, file_label, linkable_blocks};
use search::{CancelToken, Cancelled, Candidate, FuzzySet};
use ui::{Icon, IconName};
use uuid::Uuid;
use vault::VaultPath;
use workspace::{Document, Flushed, OpenVault, ShownNote, Workspace};

use crate::found::{Found, Look, search};

const MOST_FILES: usize = 20;
const MOST_PARTS: usize = 50;
/// How long the ids of blocks are that Pitaya and Obsidian make.
const ID_LEN: usize = 6;

/// Files after `[[`, headings after `[[note#`, and blocks after `[[note^`.
#[derive(Clone)]
pub struct Links {
    index: Entity<LiveIndex>,
    writing: WeakEntity<NoteEditor>,
    document: Entity<Document>,
    vault: Entity<OpenVault>,
    workspace: WeakEntity<Workspace>,
}

/// What a link that is being typed asks for.
#[derive(Debug, PartialEq, Eq)]
enum Wanted<'a> {
    File(&'a str),
    Heading { note: &'a str, query: &'a str },
    Block { note: &'a str, query: &'a str },
}

impl<'a> Wanted<'a> {
    /// `None` in the text that shows instead of the target.
    fn of(target: &'a str) -> Option<Self> {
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

/// A block of a note, as it was when the list was made.
#[derive(Clone)]
struct Block {
    range: Range<usize>,
    id: Option<String>,
}

impl Links {
    pub fn new(note: &ShownNote, index: Entity<LiveIndex>) -> Self {
        Self {
            index,
            writing: note.writing.downgrade(),
            document: note.document.clone(),
            vault: note.vault.clone(),
            workspace: note.workspace.clone(),
        }
    }

    fn files(
        &self,
        query: &str,
        look: Look,
        notes: Snapshot,
        cx: &App,
    ) -> Task<Option<Suggestions>> {
        let query = query.to_owned();
        let recent = self
            .workspace
            .read_with(cx, |workspace, _| workspace.recent_notes().to_vec())
            .unwrap_or_default();
        let icons = self.vault.read(cx).note_icons().clone();
        let find = move |cancel: &CancelToken| {
            let files = notes.suggest_files(&query, &recent, MOST_FILES, cancel)?;
            let found = files.into_iter().filter_map(|file| {
                let target = notes.link_text(file.path)?;
                let path = file_label(file.path);
                let icon = icons.get(file.path).cloned().map(Icon::emoji);
                Some(match file.alias {
                    Some(alias) => Found {
                        label: alias.to_owned(),
                        highlights: file.ranges,
                        detail: Some(path.to_owned()),
                        icon,
                        taken: format!("[[{target}|{alias}]]"),
                    },
                    None => {
                        let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
                        let before = path.len() - name.len();
                        Found {
                            label: name.to_owned(),
                            highlights: within(file.ranges, before),
                            detail: (!folder.is_empty()).then(|| folder.to_owned()),
                            icon,
                            taken: format!("[[{target}]]"),
                        }
                    }
                })
            });
            Ok(found.collect())
        };
        search(look, find, Accept::Insert, cx)
    }

    fn headings(
        note: &str,
        path: &VaultPath,
        query: &str,
        look: Look,
        notes: Snapshot,
        cx: &App,
    ) -> Task<Option<Suggestions>> {
        let (note, path, query) = (note.to_owned(), path.clone(), query.to_owned());
        let find = move |cancel: &CancelToken| {
            let Some(target) = notes.note(&path) else {
                return Ok(Vec::new());
            };
            let headings = target.suggest_headings(&query, MOST_PARTS, cancel)?;
            let found = headings.into_iter().map(|found| Found {
                label: found.heading.text.to_owned(),
                highlights: found.ranges,
                detail: Some(format!("H{}", found.heading.level)),
                icon: Some(IconName::Heading.into()),
                taken: format!("[[{note}#{}]]", heading_target(found.heading.text)),
            });
            Ok(found.collect())
        };
        search(look, find, Accept::Insert, cx)
    }

    fn blocks(
        &self,
        note: &str,
        path: &VaultPath,
        query: &str,
        typed: &Typed,
        look: Look,
        cx: &mut App,
    ) -> Task<Option<Suggestions>> {
        let accept = {
            let (this, note, path) = (self.clone(), note.to_owned(), path.clone());
            move |block: Block| {
                let (this, note, path) = (this.clone(), note.clone(), path.clone());
                Accept::Run(Rc::new(move |typed, window: &mut Window, cx: &mut App| {
                    this.link_block(&note, &path, &block, typed, window, cx);
                }))
            }
        };
        let query = query.to_owned();
        let link = look.range.clone();
        if self.document.read(cx).path() == path {
            let text = typed.text().to_string();
            let find = move |cancel: &CancelToken| find_blocks(&text, Some(link), &query, cancel);
            return search(look, find, accept, cx);
        }
        let document = self
            .vault
            .update(cx, |vault, cx| vault.open_document(path, cx));
        cx.spawn(async move |cx| {
            let document = document.await.ok()?;
            let found = cx.update(|cx| {
                let text = document.read(cx).buffer().read(cx).snapshot().to_string();
                let find = move |cancel: &CancelToken| find_blocks(&text, None, &query, cancel);
                search(look, find, accept, cx)
            });
            found.await
        })
    }

    /// Puts a link to a block into the note, after the block got an id if it had none.
    fn link_block(
        &self,
        note: &str,
        path: &VaultPath,
        block: &Block,
        typed: Range<usize>,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(id) = &block.id {
            self.insert(typed, format!("[[{note}#^{id}]]"), cx);
            return;
        }
        let id = Uuid::new_v4().simple().to_string()[..ID_LEN].to_owned();
        let link = format!("[[{note}#^{id}]]");
        if self.document.read(cx).path() == path {
            let buffer = self.document.read(cx).buffer().clone();
            buffer.update(cx, |buffer, _| buffer.start_undo_group());
            // The later place first, so that the earlier one stays right.
            if block.range.start < typed.start {
                self.insert(typed, link, cx);
                self.name_block(&self.document, block, &id, cx);
            } else {
                self.name_block(&self.document, block, &id, cx);
                self.insert(typed, link, cx);
            }
            buffer.update(cx, |buffer, _| buffer.end_undo_group());
            return;
        }
        let document = self
            .vault
            .update(cx, |vault, cx| vault.open_document(path, cx));
        let (this, block) = (self.clone(), block.clone());
        window
            .spawn(cx, async move |cx| {
                let document = match document.await {
                    Ok(document) => document,
                    Err(error) => return cx.update(|_, cx| this.report(&error, cx)),
                };
                let saved = cx.update(|_, cx| {
                    let is_named = this.name_block(&document, &block, &id, cx);
                    is_named.then(|| {
                        this.insert(typed, link, cx);
                        document.update(cx, |document, cx| document.flush(cx))
                    })
                })?;
                // Nobody else may hold the other note, so it stays here until it is saved.
                if let Some(saved) = saved
                    && saved.await != Flushed::Saved
                {
                    cx.update(|_, cx| this.report(&"the other note is not saved", cx))?;
                }
                drop(document);
                Ok(())
            })
            .detach();
    }

    /// Gives a block an id, and says whether it could.
    fn name_block(
        &self,
        document: &Entity<Document>,
        block: &Block,
        id: &str,
        cx: &mut App,
    ) -> bool {
        let buffer = document.read(cx).buffer().clone();
        let text = buffer.read(cx).snapshot().to_string();
        let blocks = linkable_blocks(&text);
        let found = blocks.iter().find(|found| found.range == block.range);
        let Some(change) = found.and_then(|found| found.name(id)) else {
            self.report(&"the note changed in the meantime", cx);
            return false;
        };
        let edited = buffer.update(cx, |buffer, cx| {
            buffer.edit([(change.range, change.text)], cx)
        });
        if let Err(error) = &edited {
            self.report(error, cx);
        }
        edited.is_ok()
    }

    fn insert(&self, typed: Range<usize>, link: String, cx: &mut App) {
        let inserted = self
            .writing
            .update(cx, |writing, cx| writing.replace(typed, &link, cx));
        match inserted {
            Ok(Ok(())) => {}
            Ok(Err(error)) => self.report(&error, cx),
            Err(error) => log::debug!("the note is closed: {error}"),
        }
    }

    fn report(&self, error: &dyn std::fmt::Display, cx: &mut App) {
        self.workspace
            .update(cx, |workspace, cx| {
                workspace.report("The block was not linked", error, cx);
            })
            .unwrap_or_else(|error| log::debug!("the workspace is closed: {error}"));
    }
}

impl SuggestionSource for Links {
    fn suggest(&self, typed: &Typed, cx: &mut App) -> Task<Option<Suggestions>> {
        let link = typed.wiki_link().filter(|link| {
            let is_mention = link.range.start > 0
                && typed
                    .text()
                    .slice(link.range.start - 1..link.range.start)
                    .ends_with('@');
            !is_mention
        });
        let (Some(link), Some(notes)) = (link, self.index.read(cx).snapshot().cloned()) else {
            return Task::ready(None);
        };
        let look = || Look {
            range: link.range.clone(),
            selects_first: true,
        };
        let source = self.document.read(cx).path().clone();
        let follow = |note: &str| notes.follow_wiki_link(note, &source).cloned();
        match Wanted::of(&link.target) {
            None => Task::ready(None),
            Some(Wanted::File(query)) => self.files(query, look(), notes, cx),
            Some(Wanted::Heading { note, query }) => match follow(note) {
                Some(path) => Self::headings(note, &path, query, look(), notes, cx),
                None => Task::ready(None),
            },
            Some(Wanted::Block { note, query }) => match follow(note) {
                Some(path) => self.blocks(note, &path, query, typed, look(), cx),
                None => Task::ready(None),
            },
        }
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

/// The blocks of a note whose first line matches. The one with the unfinished link is left out.
fn find_blocks(
    text: &str,
    link: Option<Range<usize>>,
    query: &str,
    cancel: &CancelToken,
) -> Result<Vec<Found<Block>>, Cancelled> {
    let mut blocks = linkable_blocks(text);
    blocks.retain(|block| {
        link.as_ref()
            .is_none_or(|link| link.end <= block.range.start || block.range.end <= link.start)
    });
    let passages = blocks.iter().map(|block| Candidate::label(block.passage));
    let set: FuzzySet = passages.collect();
    let found = set.search(query, &[], MOST_PARTS, cancel)?;
    let found = found.into_iter().map(|found| {
        let block = &blocks[found.index];
        Found {
            label: block.passage.to_owned(),
            highlights: found.ranges,
            detail: block.id().map(|id| format!("^{id}")),
            icon: Some(IconName::Text.into()),
            taken: Block {
                range: block.range.clone(),
                id: block.id().map(str::to_owned),
            },
        }
    });
    Ok(found.collect())
}
