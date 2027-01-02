use std::{ops::Range, rc::Rc};

use gpui::{App, Entity, Task, WeakEntity, Window};
use language::tr;
use live_index::LiveIndex;
use markdown_ui::{Accept, NoteEditor, SuggestionSource, Suggestions, Typed};
use notes_index::{Snapshot, WantedLink, linkable_blocks};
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
            let links = notes.suggest_links(&query, &recent, MOST_FILES, cancel)?;
            let found = links.into_iter().map(|link| Found {
                icon: icons.get(&link.path).cloned().map(Icon::emoji),
                label: link.label,
                highlights: link.ranges,
                detail: link.detail,
                taken: link.link,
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
            let links = notes.suggest_heading_links(&note, &path, &query, MOST_PARTS, cancel)?;
            let found = links.into_iter().map(|link| Found {
                label: link.label,
                highlights: link.ranges,
                detail: Some(format!("H{}", link.level)),
                icon: Some(IconName::Heading.into()),
                taken: link.link,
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
                    cx.update(|_, cx| this.report(&tr!("the other note is not saved"), cx))?;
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
            self.report(&tr!("the note changed in the meantime"), cx);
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
                workspace.report(tr!("The block was not linked").as_str(), error, cx);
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
        match WantedLink::of(&link.target) {
            None => Task::ready(None),
            Some(WantedLink::File(query)) => self.files(query, look(), notes, cx),
            Some(WantedLink::Heading { note, query }) => match follow(note) {
                Some(path) => Self::headings(note, &path, query, look(), notes, cx),
                None => Task::ready(None),
            },
            Some(WantedLink::Block { note, query }) => match follow(note) {
                Some(path) => self.blocks(note, &path, query, typed, look(), cx),
                None => Task::ready(None),
            },
        }
    }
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
