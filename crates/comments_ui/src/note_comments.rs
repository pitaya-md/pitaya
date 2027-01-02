use std::{ops::Range, time::Duration};

use comments::{Anchor, Comments, LOCAL_AUTHOR, Message, Thread};
use editor::{Bias, BufferEvent, ChangeSet, Selection};
use gpui::{App, AppContext, Context, Entity, SharedString, Subscription, Task};
use jiff::Timestamp;
use language::tr;
use markdown::Frontmatter;
use rustc_hash::FxHashMap;
use sync_ui::member_name;
use vault::VaultPath;
use workspace::{Document, OpenVault};

use crate::vault_comments::VaultComments;

/// How long after typing the threads remember where their text is.
const SAVE_PLACES: Duration = Duration::from_millis(1500);

/// The comments of one open note, for every view of it.
pub struct NoteComments {
    vault: Entity<VaultComments>,
    document: Entity<Document>,
    comments: Comments,
    problem: Option<SharedString>,
    places: FxHashMap<String, Place>,
    draft: Option<Range<usize>>,
    current: Option<String>,
    /// Counts what was asked of the file, so that an old answer does not replace a newer one.
    asked: usize,
    answered: usize,
    settle: Option<Task<()>>,
    /// The text was changed here since the places were saved.
    has_moved: bool,
    _subscriptions: [Subscription; 2],
}

struct Place {
    anchor: Anchor,
    /// In bytes of the whole note. `None` when the text is gone.
    range: Option<Range<usize>>,
    /// The words are there, but it can be another place with the same ones. It shows, and is never
    /// written down.
    is_guess: bool,
}

/// What a written text is for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    Draft,
    Reply(String),
    Edit { thread: String, message: String },
}

impl NoteComments {
    /// Everyone who asks for a note gets the same comments.
    pub fn of(
        vault: &Entity<OpenVault>,
        document: &Entity<Document>,
        cx: &mut App,
    ) -> Entity<Self> {
        let vault = VaultComments::of(vault, cx);
        if let Some(note) = vault.read(cx).note(document) {
            return note;
        }
        let note = cx.new(|cx| Self::new(vault.clone(), document.clone(), cx));
        vault.update(cx, |vault, _| vault.add_note(document, &note));
        note
    }

    fn new(
        vault: Entity<VaultComments>,
        document: Entity<Document>,
        cx: &mut Context<Self>,
    ) -> Self {
        let buffer = document.read(cx).buffer().clone();
        let sync = vault.read(cx).sync().clone();
        let subscriptions = [
            cx.subscribe(&buffer, |this, _, BufferEvent::Edited(edit), cx| {
                this.follow_edit(&edit.changes, cx);
            }),
            cx.observe(&sync, |_, _, cx| cx.notify()),
        ];
        cx.on_release(|this, cx| this.save_places(cx)).detach();
        let path = document.read(cx).path().clone();
        let current = vault.update(cx, |vault, _| vault.take_wanted(&path));
        let mut this = Self {
            vault,
            document,
            comments: Comments::default(),
            problem: None,
            places: FxHashMap::default(),
            draft: None,
            current,
            asked: 0,
            answered: 0,
            settle: None,
            has_moved: false,
            _subscriptions: subscriptions,
        };
        this.reload(cx);
        this
    }

    pub fn path(&self, cx: &App) -> VaultPath {
        self.document.read(cx).path().clone()
    }

    /// Why the comments cannot be read.
    pub fn problem(&self) -> Option<&SharedString> {
        self.problem.as_ref()
    }

    /// Every thread, in the order of the note.
    pub fn threads(&self) -> Vec<&Thread> {
        let mut threads: Vec<_> = self.comments.threads.values().collect();
        let start = |thread: &Thread| self.place(&thread.id).map(|place| place.start);
        threads.sort_by(|left, right| left.order(start(left), right, start(right)));
        threads
    }

    /// Where the text of a thread is, in bytes of the note. `None` when it is gone.
    pub fn place(&self, thread: &str) -> Option<Range<usize>> {
        self.places.get(thread)?.range.clone()
    }

    /// The text that a new thread will be about, while the user writes it. Empty when the text is
    /// gone.
    pub fn draft(&self) -> Option<&Range<usize>> {
        self.draft.as_ref()
    }

    pub(crate) fn text(&self, range: Range<usize>, cx: &App) -> SharedString {
        let text = self.document.read(cx).buffer().read(cx).snapshot();
        text.slice(range).into_owned().into()
    }

    /// The thread that the user looks at.
    pub fn current(&self) -> Option<&str> {
        self.current.as_deref()
    }

    pub fn set_current(&mut self, thread: Option<String>, cx: &mut Context<Self>) {
        if self.current != thread {
            self.current = thread;
            cx.notify();
        }
    }

    /// The open threads whose text is still there, with their places.
    pub(crate) fn marked(&self) -> impl Iterator<Item = (&str, Range<usize>)> {
        let open = self.comments.threads.values();
        let open = open.filter(|thread| !thread.is_resolved());
        open.filter_map(|thread| Some((thread.id.as_str(), self.place(&thread.id)?)))
    }

    /// The open thread that a selection is about: one with exactly this text, or else the smallest
    /// around the caret.
    pub(crate) fn thread_at(&self, selection: &Selection) -> Option<String> {
        let range = selection.range();
        let around = self
            .marked()
            .filter(|(_, place)| place.start <= selection.head && selection.head <= place.end);
        let best = around.min_by_key(|(thread, place)| {
            let is_current = Some(*thread) == self.current();
            (*place != range, place.len(), !is_current)
        });
        best.map(|(thread, _)| thread.to_owned())
    }

    /// The open thread after the one at `caret`, or before it.
    pub(crate) fn next_thread(
        &self,
        caret: usize,
        is_forward: bool,
    ) -> Option<(String, Range<usize>)> {
        let mut threads: Vec<_> = self.threads();
        threads.retain(|thread| !thread.is_resolved() && self.place(&thread.id).is_some());
        let current = threads
            .iter()
            .position(|thread| Some(thread.id.as_str()) == self.current());
        let last = threads.len().checked_sub(1)?;
        let is_after = |thread: &&Thread| {
            let place = self.place(&thread.id);
            place.is_some_and(|place| place.start > caret)
        };
        let next = match (current, is_forward) {
            (Some(current), true) => (current + 1) % threads.len(),
            (Some(current), false) => current.checked_sub(1).unwrap_or(last),
            (None, true) => threads.iter().position(is_after).unwrap_or(0),
            (None, false) => {
                let before = threads.iter().position(is_after).unwrap_or(threads.len());
                before.checked_sub(1).unwrap_or(last)
            }
        };
        let thread = threads.get(next)?;
        Some((thread.id.clone(), self.place(&thread.id)?))
    }

    /// Who comments here, or why nobody can.
    pub fn author(&self, cx: &App) -> Result<String, SharedString> {
        let sync = self.vault.read(cx).sync().read(cx);
        if sync.link().is_none() {
            return Err(tr!("The vault is still opening").into());
        }
        if !sync.is_linked() {
            return Ok(LOCAL_AUTHOR.to_owned());
        }
        if !sync.can_write(self.document.read(cx).path()) {
            return Err(tr!("You can read this note but not comment on it").into());
        }
        let account = sync
            .account()
            .and_then(|account| account.read(cx).signed_in());
        account
            .map(|account| account.user_id.to_string())
            .ok_or_else(|| tr!("Sign in to sync to comment").into())
    }

    /// Why other people do not have the latest comments yet.
    pub fn waiting(&self, cx: &App) -> Option<String> {
        let sidecar = comments::sidecar(self.document.read(cx).path()).ok()?;
        let sync = self.vault.read(cx).sync().read(cx);
        let mut waiting = sync.status().waiting.iter();
        let file = waiting.find(|file| file.path == sidecar.as_vault_path().as_str())?;
        Some(file.reason.clone())
    }

    /// The names that a comment can mention, with the user ids.
    pub(crate) fn people(&self, cx: &App) -> Vec<(String, String)> {
        let members = self.vault.read(cx).sync().read(cx).members().iter();
        let people = members.map(|member| {
            let name = member_name(member).to_owned();
            (name, member.user_id.to_string())
        });
        people.collect()
    }

    pub(crate) fn name_of(&self, author: &str, cx: &App) -> SharedString {
        if self.author(cx).is_ok_and(|own| own == author) {
            return tr!("You").into();
        }
        if author == LOCAL_AUTHOR {
            return tr!("Written before sync").into();
        }
        let people = self.people(cx).into_iter();
        let mut known = people.filter(|(_, id)| id == author);
        known
            .next()
            .map_or_else(|| tr!("Unknown member").into(), |(name, _)| name.into())
    }

    /// Lets the user write a comment on a part of the note.
    pub(crate) fn start_draft(
        &mut self,
        range: Range<usize>,
        cx: &mut Context<Self>,
    ) -> Result<(), SharedString> {
        self.author(cx)?;
        let text = self.source(cx);
        let start = range.start.max(body_start(&text));
        let quote = text.get(start..range.end).unwrap_or_default();
        let start = start + (quote.len() - quote.trim_start().len());
        let end = start + quote.trim().len();
        if start == end {
            return Err(tr!("Select text of the note to comment on").into());
        }
        self.draft = Some(start..end);
        self.current = None;
        cx.notify();
        Ok(())
    }

    pub(crate) fn drop_draft(&mut self, cx: &mut Context<Self>) {
        self.draft = None;
        cx.notify();
    }

    /// Keeps what the user wrote.
    pub fn submit(
        &mut self,
        target: &Target,
        text: &str,
        cx: &mut Context<Self>,
    ) -> Task<Result<(), SharedString>> {
        let author = match self.author(cx) {
            Ok(author) => author,
            Err(problem) => return Task::ready(Err(problem)),
        };
        let people = self.people(cx);
        let names: Vec<_> = people.iter().map(|(name, _)| name).collect();
        let body = comments::stored(text, &names);
        let mentions = comments::mentioned(&body).into_iter().filter_map(|name| {
            let mut people = people.iter();
            people.find_map(|(known, id)| (known.trim() == name).then(|| id.clone()))
        });
        let mentions: Vec<_> = mentions.collect();
        let now = Timestamp::now().as_millisecond();
        let message = Message::new(&author, &body, mentions, now);
        match target.clone() {
            Target::Draft => {
                let source = self.source(cx);
                let start = body_start(&source);
                let Some(range) = self.draft.clone().filter(|draft| {
                    !draft.is_empty() && draft.start >= start && draft.end <= source.len()
                }) else {
                    let gone = tr!("The text is gone. Select another one to comment on.");
                    return Task::ready(Err(gone.into()));
                };
                let anchor = Anchor::of(&source[start..], range.start - start..range.end - start);
                let added = self.change(
                    move |comments| comments.add_thread(anchor.clone(), message.clone()),
                    cx,
                );
                cx.spawn(async move |this, cx| {
                    let thread = added.await?;
                    this.update(cx, |this, cx| {
                        this.draft = None;
                        this.current = Some(thread);
                        cx.notify();
                    })
                    .ok();
                    Ok(())
                })
            }
            Target::Reply(thread) => {
                let replied =
                    self.change(move |comments| comments.reply(&thread, message.clone()), cx);
                or_gone(replied, cx)
            }
            Target::Edit {
                thread,
                message: id,
            } => {
                let edited = self.change(
                    move |comments| {
                        let Message { body, mentions, .. } = message.clone();
                        comments.edit(&thread, &id, &author, &body, mentions, now)
                    },
                    cx,
                );
                or_gone(edited, cx)
            }
        }
    }

    pub(crate) fn set_resolved(
        &mut self,
        thread: String,
        is_resolved: bool,
        cx: &mut Context<Self>,
    ) {
        let Ok(author) = self.author(cx) else {
            return;
        };
        let now = Timestamp::now().as_millisecond();
        let change = move |comments: &mut Comments| {
            if is_resolved {
                comments.resolve(&thread, &author, now);
            } else {
                comments.reopen(&thread);
            }
        };
        self.change(change, cx).detach();
    }

    pub(crate) fn delete(&mut self, thread: String, message: String, cx: &mut Context<Self>) {
        let Ok(author) = self.author(cx) else {
            return;
        };
        let now = Timestamp::now().as_millisecond();
        let change = move |comments: &mut Comments| {
            comments.delete(&thread, &message, &author, now);
        };
        self.change(change, cx).detach();
    }

    /// Changes the file, and then what shows. A problem shows in the panel too.
    fn change<R: Send + 'static>(
        &mut self,
        change: impl FnMut(&mut Comments) -> R + Send + 'static,
        cx: &mut Context<Self>,
    ) -> Task<Result<R, SharedString>> {
        let path = self.path(cx);
        self.ask(move |vault| comments::change(vault, &path, change), cx)
    }

    pub(crate) fn reload(&mut self, cx: &mut Context<Self>) {
        let path = self.path(cx);
        self.ask(
            move |vault| comments::read(vault, &path).map(|comments| ((), comments)),
            cx,
        )
        .detach();
    }

    fn ask<R: Send + 'static>(
        &mut self,
        work: impl FnOnce(&vault::Vault) -> Result<(R, Comments), comments::Error> + Send + 'static,
        cx: &mut Context<Self>,
    ) -> Task<Result<R, SharedString>> {
        self.asked += 1;
        let asked = self.asked;
        let answer = self.vault.read(cx).run(work);
        cx.spawn(async move |this, cx| {
            let answer = answer.await.map_err(|_| tr!("The vault was closed"))?;
            let (result, comments) = match answer {
                Ok((result, comments)) => (Ok(result), Ok(comments)),
                Err(error) => {
                    log::error!("the comments of a note cannot be used: {error}");
                    let problem = SharedString::from(tr!("Comments cannot be used: {error}"));
                    (Err(problem.clone()), Err(problem))
                }
            };
            this.update(cx, |this, cx| {
                if asked > this.answered {
                    this.answered = asked;
                    this.show(comments, cx);
                }
            })
            .ok();
            result
        })
    }

    fn show(&mut self, comments: Result<Comments, SharedString>, cx: &mut Context<Self>) {
        match comments {
            Ok(comments) => {
                self.comments = comments;
                self.problem = None;
                self.find_places(cx);
            }
            Err(problem) => self.problem = Some(problem),
        }
        cx.notify();
    }

    fn source(&self, cx: &App) -> String {
        let buffer = self.document.read(cx).buffer().read(cx);
        buffer.snapshot().to_string()
    }

    /// Finds the text of the threads that are new or whose text was gone. The others were followed
    /// through every edit. Text that was deleted here only comes back where it was, for example with
    /// an undo.
    fn find_places(&mut self, cx: &App) {
        let threads = &self.comments.threads;
        let is_known = |place: Option<&Place>, thread: &Thread| {
            place.is_some_and(|place| {
                place.range.is_some() && !place.is_guess && place.anchor == thread.anchor
            })
        };
        self.places.retain(|id, _| threads.contains_key(id));
        let mut lost = threads
            .values()
            .filter(|thread| !is_known(self.places.get(&thread.id), thread))
            .peekable();
        if lost.peek().is_none() {
            return;
        }
        let source = self.source(cx);
        let start = body_start(&source);
        let found: Vec<_> = lost
            .map(|thread| {
                let anchor = thread.anchor.clone();
                let was_lost = self
                    .places
                    .get(&thread.id)
                    .is_some_and(|place| place.range.is_none() && place.anchor == anchor);
                let body = &source[start..];
                let range = anchor.find(body);
                let is_guess = range
                    .as_ref()
                    .is_some_and(|range| !anchor.is_surely_at(body, range));
                let range = range.filter(|_| !(is_guess && was_lost));
                let place = Place {
                    anchor,
                    range: range.map(|range| range.start + start..range.end + start),
                    is_guess,
                };
                (thread.id.clone(), place)
            })
            .collect();
        self.places.extend(found);
    }

    fn follow_edit(&mut self, changes: &ChangeSet, cx: &mut Context<Self>) {
        let mapped = |range: &Range<usize>| {
            let start = changes.map_offset(range.start, Bias::Right);
            start..changes.map_offset(range.end, Bias::Left).max(start)
        };
        let mut is_any_lost = false;
        for place in self.places.values_mut() {
            if let Some(range) = &place.range {
                let range = mapped(range);
                is_any_lost |= range.is_empty();
                place.range = (!range.is_empty()).then_some(range);
            }
        }
        if let Some(draft) = &mut self.draft {
            *draft = mapped(draft);
        }
        if is_any_lost {
            cx.notify();
        }
        if self.places.is_empty() {
            return;
        }
        // Text that came from the file has its places from whoever wrote it.
        self.has_moved |= self.document.read(cx).is_unsaved(cx);
        self.settle = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SAVE_PLACES).await;
            this.update(cx, |this, cx| {
                this.settle = None;
                this.find_places(cx);
                this.save_places(cx);
                cx.notify();
            })
            .ok();
        }));
    }

    /// Writes down where the threads are now, for other devices and the next time.
    fn save_places(&mut self, cx: &mut App) {
        if !std::mem::take(&mut self.has_moved) || self.author(cx).is_err() {
            return;
        }
        let source = self.source(cx);
        let start = body_start(&source);
        let mut moved = Vec::new();
        for (thread, place) in &mut self.places {
            let range = place.range.clone();
            let Some(range) = range.filter(|range| !place.is_guess && range.start >= start) else {
                continue;
            };
            let anchor = Anchor::of(&source[start..], range.start - start..range.end - start);
            let is_same = (anchor.from, anchor.to) == (place.anchor.from, place.anchor.to)
                && anchor.quote == place.anchor.quote;
            if !is_same {
                let old = std::mem::replace(&mut place.anchor, anchor.clone());
                moved.push((thread.clone(), old, anchor));
            }
        }
        if moved.is_empty() {
            return;
        }
        for (thread, _, anchor) in &moved {
            if let Some(thread) = self.comments.threads.get_mut(thread) {
                thread.anchor = anchor.clone();
            }
        }
        let path = self.path(cx);
        drop(self.vault.read(cx).run(move |vault| {
            // The comments of a note in the trash are not here any more.
            if comments::read(vault, &path).is_ok_and(|comments| comments.threads.is_empty()) {
                return;
            }
            let saved = comments::change(vault, &path, |comments| {
                for (thread, old, anchor) in &moved {
                    if let Some(thread) = comments.threads.get_mut(thread)
                        && thread.anchor == *old
                    {
                        thread.anchor = anchor.clone();
                    }
                }
            });
            if let Err(error) = saved {
                log::error!("the places of the comments of {path} were not saved: {error}");
            }
        }));
    }
}

fn or_gone(
    changed: Task<Result<bool, SharedString>>,
    cx: &Context<NoteComments>,
) -> Task<Result<(), SharedString>> {
    cx.spawn(async move |_, _| {
        if changed.await? {
            Ok(())
        } else {
            Err(tr!("The comment was deleted in the meantime").into())
        }
    })
}

/// Anchors count from the end of the frontmatter.
fn body_start(source: &str) -> usize {
    Frontmatter::read(source).map_or(0, |frontmatter| frontmatter.range().end)
}
