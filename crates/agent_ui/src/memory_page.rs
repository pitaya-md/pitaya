//! The tab with what agents suggested and wrote. All that decides something is in `memory`.

mod correction;
mod detail;
mod history;
mod question;
mod rows;
mod words;

use std::collections::HashMap;

use gpui::{
    AnyElement, App, AppContext, Context, Div, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, ParentElement, Pixels, Rems, Render, SharedString, Styled,
    Subscription, Task, WeakEntity, Window, canvas, div, prelude::FluentBuilder, px,
};
use language::{Text, tr};
use markdown_ui::MessageField;
use memory::{
    Kind,
    store::{
        self, Answered, ChangeId, Decision, NoteChange, RunId, Store, StoreError, Stored,
        SuggestionId, SuggestionReview, Undone, UndoneRun,
    },
};
use row_list::{Row, RowList, RowListEvent};
use serde_json::{Value, json};
use settings_ui::open_settings;
use ui::{
    Alert, AlertButton, Button, ButtonRole, ButtonVariant, ChoicePill, ChoicePills, ControlSize,
    IconName, SegmentedControl, ThemeContext, rems_from_px, show_alert,
};
use vault::VaultPath;
use workspace::{Flushed, Item, ItemEvent, ItemKind, Location, OpenItem, Workspace};

use self::{
    correction::{Corrected, Correction},
    detail::{Replaced, Shown, ShownChange, ShownMemory, ShownSuggestion, ShownUnreviewed},
    history::{PastChange, Run},
    rows::{Key, PageRow},
    words::{agent_name, name, quoted, title},
};
use crate::{AgentMemory, agent_memory::sentence, settings_page};

pub(crate) const COMMAND: &str = "agents.review";

const LIST_WIDTH: Rems = rems_from_px(368.);
const WIDEST_TEXT: Rems = rems_from_px(680.);
/// Below this the list and what is in a row show one after the other.
const TWO_COLUMNS: Rems = rems_from_px(760.);
const ROW_HEIGHT: Pixels = px(54.);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Section {
    /// What waits for the person.
    #[default]
    Review,
    /// What agents take as true.
    Memories,
    /// What agents did in the last days.
    History,
}

impl Section {
    const ALL: [Self; 3] = [Self::Review, Self::Memories, Self::History];

    fn id(self) -> &'static str {
        match self {
            Self::Review => "review",
            Self::Memories => "memories",
            Self::History => "history",
        }
    }

    fn parse(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|section| section.id() == id)
    }

    fn when_empty(self) -> (IconName, Text, Text) {
        match self {
            Self::Review => (
                IconName::Check,
                tr!("All reviewed"),
                tr!("When an agent suggests or changes something, it shows here."),
            ),
            Self::Memories => (
                IconName::Bulb,
                tr!("No memories here"),
                tr!("What agents learn about your work shows here."),
            ),
            Self::History => (
                IconName::History,
                tr!("No changes yet"),
                tr!("What agents did in the last 30 days shows here."),
            ),
        }
    }
}

pub struct MemoryPage {
    memory: Entity<AgentMemory>,
    workspace: WeakEntity<Workspace>,
    section: Section,
    /// Which memories the list has. Nothing for all of them.
    kind: Option<Kind>,
    list: Entity<RowList<PageRow>>,
    memories: Vec<Stored>,
    history: Vec<PastChange>,
    reading: Task<()>,
    reading_problem: Option<SharedString>,
    /// The row that each section showed last.
    selected: HashMap<Section, Key>,
    shown: Option<Shown>,
    /// What the person took and left out of the suggestions that they looked at before.
    earlier: HashMap<SuggestionId, SuggestionReview>,
    corrections: HashMap<Key, Correction>,
    problem: Option<SharedString>,
    /// What the last answer did, below the list.
    news: Option<News>,
    is_answering: bool,
    /// Whether a page that is too narrow for both shows the selected row and not the list.
    is_open: bool,
    width: Pixels,
    _subscriptions: [Subscription; 3],
}

impl MemoryPage {
    pub const ID: &'static str = "memory";

    pub(crate) fn kind() -> ItemKind {
        let open = |request, window: &mut Window, cx: &mut App| {
            Task::ready(Ok(cx.new(|cx| Self::new(request, window, cx))))
        };
        ItemKind::new(Self::ID, tr!("Memory"), open).icon(IconName::Bulb)
    }

    /// Shows what waits for the person, or the settings while the feature is off.
    pub fn open(workspace: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>) {
        let memory = AgentMemory::of(workspace.vault(), cx);
        if !memory.read(cx).is_on() {
            open_settings(Some(settings_page::PAGE), cx);
            return;
        }
        let section = Section::Review;
        let state = json!({ "section": section.id() });
        workspace.open(Location::new(Self::ID, None, state), window, cx);
        let item = workspace.pane().read(cx).active_item();
        if let Some(page) = item.and_then(|item| item.downcast::<Self>()) {
            page.update(cx, |page, cx| page.show_section(section, window, cx));
        }
    }

    fn new(request: OpenItem, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let OpenItem {
            location,
            vault,
            workspace,
        } = request;
        let memory = AgentMemory::of(&vault, cx);
        let list = cx.new(|cx| {
            RowList::new(tr!("Memory"), cx)
                .with_row_height(cx.theme().metrics.scaled(ROW_HEIGHT))
                .beside_content()
        });
        let subscriptions = [
            cx.observe_in(&memory, window, |this, _, window, cx| {
                this.show_rows(window, cx);
                this.read(window, cx);
            }),
            cx.observe_in(&list, window, |this, _, window, cx| {
                this.follow_selection(window, cx);
            }),
            cx.subscribe_in(&list, window, |this, _, event, window, cx| match event {
                RowListEvent::Opened(_) => {
                    this.is_open = true;
                    cx.notify();
                }
                RowListEvent::Removed(PageRow::Run { id: Some(run), .. }) => {
                    this.ask_to_undo_run(*run, window, cx);
                }
                _ => {}
            }),
        ];
        let section = location.state["section"].as_str().and_then(Section::parse);
        let mut page = Self {
            memory,
            workspace,
            section: section.unwrap_or_default(),
            kind: None,
            list,
            memories: Vec::new(),
            history: Vec::new(),
            reading: Task::ready(()),
            reading_problem: None,
            selected: HashMap::new(),
            shown: None,
            earlier: HashMap::new(),
            corrections: HashMap::new(),
            problem: None,
            news: None,
            is_answering: false,
            is_open: false,
            width: Pixels::ZERO,
            _subscriptions: subscriptions,
        };
        page.show_rows(window, cx);
        page.read(window, cx);
        page
    }

    pub fn show_section(&mut self, section: Section, window: &mut Window, cx: &mut Context<Self>) {
        if self.section == section {
            return;
        }
        self.section = section;
        self.is_open = false;
        self.problem = None;
        self.news = None;
        self.show_rows(window, cx);
        self.select_last(window, cx);
        self.read(window, cx);
        cx.emit(ItemEvent::Moved);
    }

    fn show_kind(&mut self, kind: Option<Kind>, window: &mut Window, cx: &mut Context<Self>) {
        self.kind = kind;
        self.show_rows(window, cx);
    }

    /// Shows a memory where the person answers it.
    fn review(&mut self, key: Key, window: &mut Window, cx: &mut Context<Self>) {
        self.selected.insert(Section::Review, key);
        self.show_section(Section::Review, window, cx);
        self.is_open = true;
    }

    /// Reads what the disk has for the section. What the page showed stays until then.
    fn read(&mut self, window: &Window, cx: &mut Context<Self>) {
        if !self.memory.read(cx).is_on() {
            self.memories.clear();
            self.history.clear();
            self.reading = Task::ready(());
            return;
        }
        let store = Store::new(self.memory.read(cx).vault().clone());
        let needs_history = self.section == Section::History;
        let read = cx.background_spawn(async move {
            let memories = store.memories()?;
            let history = match needs_history {
                true => Some(store.history(usize::MAX)?),
                false => None,
            };
            let history = history.map(|history| history.into_iter().map(PastChange::new).collect());
            Ok::<_, StoreError>((memories, history))
        });
        self.reading = cx.spawn_in(window, async move |this, cx| {
            let read = read.await;
            this.update_in(cx, |this, window, cx| {
                this.reading_problem = None;
                match read {
                    Ok((memories, history)) => {
                        this.memories = memories;
                        if let Some(history) = history {
                            this.history = history;
                        }
                    }
                    Err(error) => {
                        log::error!("the memories could not be read: {error}");
                        this.reading_problem = Some(sentence(&error));
                    }
                }
                this.show_rows(window, cx);
                cx.notify();
            })
            .ok();
        });
    }

    fn rows(&self, cx: &App) -> Vec<PageRow> {
        match self.section {
            Section::Review => {
                let inbox = self.memory.read(cx).inbox();
                let suggestions = inbox.suggestions.iter().map(PageRow::suggestion);
                let memories = inbox.memories.iter().map(PageRow::unreviewed);
                let doubts = inbox.doubts.iter().map(PageRow::doubt);
                let mut rows: Vec<_> = suggestions.chain(doubts).chain(memories).collect();
                let left = self.corrections.values().filter(|correction| {
                    let key = correction.of.key();
                    let is_listed = rows.iter().any(|row| row.key().as_ref() == Some(&key));
                    !is_listed && correction.is_changed(cx)
                });
                let left = left.map(|correction| {
                    PageRow::correction(correction.of.key(), correction.title.clone())
                });
                let left: Vec<_> = left.collect();
                rows.extend(left);
                rows
            }
            Section::Memories => PageRow::memories(&self.memories, self.kind),
            Section::History => PageRow::history(&self.history, |run| {
                run.left_notes().any(|note| self.may_write_note(note, cx))
            }),
        }
    }

    fn show_rows(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let moved = self.follow_renames(cx);
        let rows = self.rows(cx);
        let empty_text = match (self.section, self.kind) {
            (Section::Memories, Some(_)) => tr!("No memories of this kind").as_str(),
            _ => "",
        };
        let is_same_section = self.selected.get(&self.section) == self.selected_key(cx).as_ref();
        let keeps_place = is_same_section && self.section == Section::Review;
        let is_unselected = self.list.update(cx, |list, cx| {
            let selected = list.selected().and_then(Row::key);
            let mut before = list.rows().iter();
            let place = before.position(|row| row.key() == selected);
            list.set_rows(rows, empty_text, cx);
            if let Some((_, now)) = moved.iter().find(|(old, _)| Some(old) == selected.as_ref()) {
                list.select_key(now, cx);
            }
            let next = place.filter(|_| keeps_place && list.selected().is_none());
            let next = next.and_then(|place| list.rows().get(place).or(list.rows().last())?.key());
            if let Some(next) = next {
                list.select_key(&next, cx);
            }
            list.selected().is_none()
        });
        if is_unselected {
            self.select_last(window, cx);
        } else {
            self.follow_selection(window, cx);
        }
        cx.notify();
    }

    /// Takes the corrections along with the memories that were renamed.
    fn follow_renames(&mut self, cx: &App) -> Vec<(Key, Key)> {
        let waiting = &self.memory.read(cx).inbox().memories;
        let mut moved = Vec::new();
        for (key, correction) in &mut self.corrections {
            if let Some(now) = correction.follow(waiting) {
                moved.push((key.clone(), now));
            }
        }
        for (old, now) in &moved {
            if let Some(correction) = self.corrections.remove(old) {
                self.corrections.insert(now.clone(), correction);
            }
            if self.selected.get(&Section::Review) == Some(old) {
                self.selected.insert(Section::Review, now.clone());
            }
        }
        moved
    }

    /// Selects what the section showed last, or its first row.
    fn select_last(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let last = self.selected.get(&self.section).cloned();
        self.list.update(cx, |list, cx| {
            let keys = || list.rows().iter().filter_map(Row::key);
            let is_there = |last: &Key| keys().any(|key| key == *last);
            if let Some(key) = last.filter(is_there).or_else(|| keys().next()) {
                list.select_key(&key, cx);
            }
        });
        self.follow_selection(window, cx);
    }

    fn selected_key(&self, cx: &App) -> Option<Key> {
        self.list.read(cx).selected().and_then(Row::key)
    }

    /// Shows the selected row. Keeps the choices of the person for each suggestion.
    fn follow_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let key = self.selected_key(cx);
        if self.selected.get(&self.section) != key.as_ref() {
            self.problem = None;
            let mut corrections = std::mem::take(&mut self.corrections);
            corrections.retain(|other, correction| {
                Some(other) == key.as_ref() || correction.is_changed(cx)
            });
            self.corrections = corrections;
        }
        if let Some(Shown::Suggestion(shown)) = &self.shown {
            let id = shown.open.suggestion.id;
            self.earlier.insert(id, shown.review.clone());
        }
        let shown = self.shown.take();
        self.shown = key
            .as_ref()
            .and_then(|key| self.shown_for(key, shown, window, cx));
        match key {
            Some(key) => self.selected.insert(self.section, key),
            None => self.selected.remove(&self.section),
        };
        cx.notify();
    }

    /// `before` is what the page showed, which stays while nothing about it changed.
    fn shown_for(
        &mut self,
        key: &Key,
        before: Option<Shown>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Shown> {
        match key {
            Key::Suggestion(id) => {
                let mut open = self.memory.read(cx).inbox().suggestions.iter();
                let open = open.find(|open| open.suggestion.id == *id)?;
                if let Some(Shown::Suggestion(before)) = before
                    && before.open == *open
                {
                    return Some(Shown::Suggestion(before));
                }
                let shown = ShownSuggestion::new(open.clone(), self.earlier.remove(id));
                Some(Shown::Suggestion(Box::new(shown)))
            }
            Key::Unreviewed(path) => {
                let mut memories = self.memory.read(cx).inbox().memories.iter();
                let memory = memories.find(|memory| memory.path == *path)?;
                if let Some(Shown::Unreviewed(before)) = before
                    && before.memory == *memory
                {
                    return Some(Shown::Unreviewed(before));
                }
                let shown = ShownUnreviewed::new(memory.clone(), window, cx);
                Some(Shown::Unreviewed(Box::new(shown)))
            }
            Key::Doubt(..) => {
                let mut doubts = self.memory.read(cx).inbox().doubts.iter();
                let doubt = doubts.find(|doubt| Key::from(*doubt) == *key)?;
                Some(Shown::Doubt(Box::new(doubt.clone())))
            }
            Key::Memory(path) => {
                let mut memories = self.memories.iter();
                let stored = memories.find(|stored| stored.path == *path)?;
                let replaced = Replaced::from_links(&stored.memory.supersedes, &self.memories);
                if let Some(Shown::Memory(before)) = before
                    && before.is_of(stored, &replaced)
                {
                    return Some(Shown::Memory(before));
                }
                let shown = ShownMemory::new(stored.clone(), replaced, window, cx);
                Some(Shown::Memory(Box::new(shown)))
            }
            Key::Change(id) => {
                let mut history = self.history.iter();
                let change = history.find(|change| change.past.change.id == *id)?;
                if let Some(Shown::Change(before)) = before
                    && before.change == *change
                {
                    return Some(Shown::Change(before));
                }
                let shown = ShownChange::new(change.clone(), window, cx);
                Some(Shown::Change(Box::new(shown)))
            }
        }
    }

    fn may_write(&self, path: &VaultPath, cx: &App) -> bool {
        self.memory.read(cx).vault().may_write(path)
    }

    fn may_write_note(&self, note: &NoteChange, cx: &App) -> bool {
        self.may_write(&self.place_of(note), cx)
    }

    /// Where the note of a change is now. A person may have renamed it.
    fn place_of(&self, note: &NoteChange) -> VaultPath {
        let mut memories = self.memories.iter();
        let stored = memories.find(|stored| Some(stored.memory.id) == note.memory);
        stored.map_or_else(|| note.path.clone(), |stored| stored.path.clone())
    }

    fn has_note(&self, path: &VaultPath, cx: &App) -> bool {
        let vault = self.memory.read(cx).vault();
        vault.snapshot().entry(path).is_some()
    }

    fn open_note(&self, path: VaultPath, window: &mut Window, cx: &mut Context<Self>) {
        let workspace = self.workspace.clone();
        window.defer(cx, move |window, cx| {
            workspace
                .update(cx, |workspace, cx| {
                    workspace.open_path(path, None, window, cx);
                })
                .ok();
        });
    }

    /// Shows and says it. A toast would lie over the buttons for the next answer.
    fn report(&mut self, news: News, cx: &mut Context<Self>) {
        self.workspace
            .update(cx, |workspace, cx| workspace.say(news.text.clone(), cx))
            .ok();
        self.news = Some(news);
        cx.notify();
    }

    /// Asks the store for something and shows why it did not happen.
    fn answer<R: Send + 'static>(
        &mut self,
        notes: Vec<VaultPath>,
        answer: impl FnOnce(&Store) -> store::Result<R> + Send + 'static,
        then: impl FnOnce(&mut Self, R, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        if self.is_answering {
            return;
        }
        self.is_answering = true;
        self.problem = None;
        self.news = None;
        cx.notify();
        let memory = self.memory.clone();
        let answered = memory.update(cx, |memory, cx| memory.answer(notes, answer, cx));
        cx.spawn(async move |this, cx| {
            let answered = answered.await;
            this.update(cx, |this, cx| {
                this.is_answering = false;
                match answered {
                    Ok(answered) => then(this, answered, cx),
                    Err(problem) => this.problem = Some(problem),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn accept(&mut self, cx: &mut Context<Self>) {
        match &self.shown {
            Some(Shown::Suggestion(shown)) => {
                let review = shown.review.clone();
                let path = shown.open.suggestion.path.clone();
                self.answer(
                    vec![path.clone()],
                    move |store| store.answer_suggestion(&review),
                    move |this, answered, cx| {
                        this.tell(&path, answered, cx);
                    },
                    cx,
                );
            }
            Some(Shown::Unreviewed(shown)) => {
                let (path, seen) = (shown.memory.path.clone(), shown.memory.revision);
                let title = title(&shown.memory.memory, &shown.memory.path);
                let text = tr!("“{title}” is reviewed.").into();
                self.answer(
                    vec![path.clone()],
                    move |store| store.accept(&path, seen),
                    |this, _, cx| this.report(News { text, undo: None }, cx),
                    cx,
                );
            }
            _ => {}
        }
    }

    /// Returns whether the note has the text.
    fn tell(&mut self, path: &VaultPath, answered: Answered, cx: &mut Context<Self>) -> bool {
        match answered {
            Answered::Applied { change, .. } => {
                let news = News {
                    text: tr!("“{path}” has the change.", path = name(path)).into(),
                    undo: change.map(|change| (change, vec![path.clone()])),
                };
                self.report(news, cx);
                true
            }
            Answered::Changed(_) => {
                self.problem = Some(tr!("The note just changed, so nothing was written.").into());
                false
            }
            Answered::Rejected => false,
        }
    }

    fn reject(&mut self, cx: &mut Context<Self>) {
        match &self.shown {
            Some(Shown::Suggestion(shown)) => {
                let suggestion = &shown.open.suggestion;
                let id = suggestion.id;
                let text = match suggestion.before {
                    Some(_) => tr!("“{name}” stays as it is.", name = name(&suggestion.path)),
                    None => tr!("“{name}” was not created.", name = name(&suggestion.path)),
                };
                let text = text.into();
                self.answer(
                    Vec::new(),
                    move |store| store.reject_suggestion(id),
                    |this, (), cx| this.report(News { text, undo: None }, cx),
                    cx,
                );
            }
            Some(Shown::Unreviewed(shown)) => {
                let Some(change) = shown.memory.changes.last() else {
                    return;
                };
                let id = change.id;
                let notes = change.notes().map(|note| self.place_of(note));
                let notes = notes.chain([shown.memory.path.clone()]).collect();
                self.undo(id, notes, cx);
            }
            _ => {}
        }
    }

    fn decide(&mut self, decision: Decision, cx: &mut Context<Self>) {
        let Some(Shown::Doubt(doubt)) = &self.shown else {
            return;
        };
        let doubt = doubt.clone();
        let notes = vec![doubt.new.path.clone(), doubt.old.path.clone()];
        let kept = match decision {
            Decision::KeepNew => Some(&doubt.new),
            Decision::KeepOld => Some(&doubt.old),
            Decision::KeepBoth => None,
        };
        let text = match kept {
            Some(kept) => tr!(
                "“{title}” is the one that is true.",
                title = title(&kept.memory, &kept.path)
            ),
            None => tr!("Both are true.").to_string(),
        };
        self.answer(
            notes.clone(),
            move |store| store.decide(&doubt, decision),
            move |this, change, cx| {
                let undo = Some((change, notes));
                let text = text.into();
                this.report(News { text, undo }, cx);
            },
            cx,
        );
    }

    fn undo_shown(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        let Some(Shown::Change(shown)) = &self.shown else {
            return;
        };
        let change = &shown.change.past.change;
        let notes = change.notes().map(|note| self.place_of(note)).collect();
        self.undo(change.id, notes, cx);
    }

    fn undo(&mut self, change: ChangeId, notes: Vec<VaultPath>, cx: &mut Context<Self>) {
        self.answer(
            notes,
            move |store| store.undo(change),
            |this, undone, cx| {
                let text = match undone {
                    Undone::Restored => tr!("The change is undone."),
                    Undone::Changed(_) => tr!("The text changed since, so nothing was undone."),
                };
                let text = text.into();
                this.report(News { text, undo: None }, cx);
            },
            cx,
        );
    }

    fn ask_to_undo_run(&mut self, id: RunId, window: &mut Window, cx: &mut Context<Self>) {
        let runs = Run::all(&self.history);
        let Some(run) = runs.into_iter().find(|run| run.id == Some(id)) else {
            return;
        };
        let count = run.left().count();
        let notes: Vec<_> = run.left_notes().map(|note| self.place_of(note)).collect();
        let message = tr!(
            "This takes back what it did in {names}. A note that changed since then stays as it \
             is. This cannot be taken back.",
            names = quoted(run.left_names())
        );
        let title = tr!(
            count,
            one: "Undo {count} change by {agent}?",
            other: "Undo {count} changes by {agent}?",
            agent = agent_name(run.agent())
        );
        let alert = Alert {
            title: title.into(),
            message: message.into(),
            buttons: vec![
                AlertButton {
                    label: tr!("Undo All").into(),
                    role: ButtonRole::Destructive,
                },
                AlertButton {
                    label: tr!("Cancel").into(),
                    role: ButtonRole::Cancel,
                },
            ],
        };
        let answer = show_alert(&alert, window, cx);
        cx.spawn(async move |this, cx| {
            if answer.await == Some(0) {
                this.update(cx, |this, cx| this.undo_run(id, count, notes, cx))
                    .ok();
            }
        })
        .detach();
    }

    /// `count` changes of the run are not undone yet.
    fn undo_run(
        &mut self,
        run: RunId,
        count: usize,
        notes: Vec<VaultPath>,
        cx: &mut Context<Self>,
    ) {
        self.answer(
            notes,
            move |store| Ok(RunAnswer::of(store, run, count)),
            |this, answer, cx| this.report(answer.news(), cx),
            cx,
        );
    }

    fn correction(&self) -> Option<&Correction> {
        self.corrections.get(self.selected.get(&self.section)?)
    }

    fn correct(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(shown) = &self.shown else {
            return;
        };
        let (of, note) = match shown {
            Shown::Suggestion(shown) => {
                let suggestion = Box::new(shown.open.suggestion.clone());
                (Corrected::Suggestion(suggestion), shown.review.text())
            }
            Shown::Unreviewed(shown) => (Corrected::from(&shown.memory), shown.memory.text.clone()),
            _ => return,
        };
        let (title, about) = (shown.title(), shown.about());
        let correction = Correction::new(of, &note, title, about, window, cx);
        self.corrections.insert(correction.of.key(), correction);
        self.problem = None;
        self.focus_correction(window, cx);
        cx.notify();
    }

    /// The person left the field with the keyboard. What they typed stays.
    fn leave_correction(
        &mut self,
        field: &Entity<MessageField>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.corrections
            .retain(|_, correction| correction.field != *field || correction.is_changed(cx));
        window.focus(&self.list.focus_handle(cx), cx);
        cx.notify();
    }

    fn drop_correction(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(key) = self.selected.get(&self.section) {
            self.corrections.remove(key);
        }
        self.problem = None;
        window.focus(&self.list.focus_handle(cx), cx);
        self.show_rows(window, cx);
    }

    fn accept_correction(&mut self, cx: &mut Context<Self>) {
        let Some(correction) = self.correction() else {
            return;
        };
        let (of, text) = (correction.of.clone(), correction.note(cx));
        let (field, path) = (correction.field.clone(), of.path().clone());
        let notes = vec![path.clone()];
        match of {
            Corrected::Suggestion(shown) => self.answer(
                notes,
                move |store| store.accept_suggestion_with_edits(&shown, &text),
                move |this, answered, cx| {
                    if this.tell(&path, answered, cx) {
                        this.finish_correction(&field);
                    }
                },
                cx,
            ),
            Corrected::Memory { seen, .. } => self.answer(
                notes,
                move |store| store.accept_with_edits(&path, seen, &text),
                move |this, _, _| this.finish_correction(&field),
                cx,
            ),
        }
    }

    fn finish_correction(&mut self, field: &Entity<MessageField>) {
        self.corrections
            .retain(|_, correction| correction.field != *field);
    }

    fn is_narrow(&self, window: &Window) -> bool {
        self.width > Pixels::ZERO && self.width < TWO_COLUMNS.to_pixels(window.rem_size())
    }

    fn sections(&self, cx: &Context<Self>) -> SegmentedControl {
        let labels = [tr!("Review"), tr!("Memories"), tr!("History")];
        let selected = Section::ALL.iter().position(|other| *other == self.section);
        let this = cx.weak_entity();
        SegmentedControl::new(
            "section",
            tr!("What to show"),
            labels,
            selected.unwrap_or_default(),
        )
        .on_select(move |index, window, cx| {
            let section = Section::ALL[index];
            this.update(cx, |this, cx| this.show_section(section, window, cx))
                .ok();
        })
    }

    fn kinds(&self, cx: &Context<Self>) -> ChoicePills {
        let names = [
            tr!("All"),
            tr!("Decisions"),
            tr!("Preferences"),
            tr!("Facts"),
            tr!("Steps"),
        ]
        .map(ChoicePill::new);
        let mut kinds = Kind::ALL.iter();
        let selected = kinds.position(|kind| Some(*kind) == self.kind);
        let selected = selected.map_or(0, |index| index + 1);
        let this = cx.weak_entity();
        ChoicePills::new("kind", tr!("Kind of memory"), names, Some(selected))
            .compact()
            .on_select(move |index, window, cx| {
                let kind = index.checked_sub(1).map(|index| Kind::ALL[index]);
                this.update(cx, |this, cx| this.show_kind(kind, window, cx))
                    .ok();
            })
    }

    fn render_problem(&self, cx: &App) -> Option<Div> {
        let problem = self.reading_problem.clone();
        let problem = problem.or_else(|| self.memory.read(cx).problem().cloned())?;
        let problem = div()
            .flex_none()
            .px(rems_from_px(20.))
            .pt(rems_from_px(12.))
            .text_center()
            .text_color(cx.theme().colors.error_text)
            .child(problem);
        Some(problem)
    }

    fn render_list(&self, is_narrow: bool, cx: &Context<Self>) -> impl IntoElement + use<> {
        let kinds = (self.section == Section::Memories)
            .then(|| div().pl(rems_from_px(10.)).child(self.kinds(cx)));
        let is_empty = self.list.read(cx).rows().is_empty() && self.kind.is_none();
        let list = match is_narrow && is_empty {
            true => self.nothing(cx),
            false => self.list.clone().into_any_element(),
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(rems_from_px(12.))
            .px(rems_from_px(12.))
            .pt(rems_from_px(12.))
            .children(kinds)
            .child(div().flex_1().min_h_0().child(list))
            .children(self.news.as_ref().map(|news| self.render_news(news, cx)))
    }

    fn list_and_side(&self, is_narrow: bool, cx: &Context<Self>) -> AnyElement {
        let shows_side = !is_narrow || (self.is_open && self.shown.is_some());
        let shows_list = !is_narrow || !shows_side;
        let border = cx.theme().colors.border_subtle;
        let list = shows_list.then(|| {
            div()
                .h_full()
                .map(|column| match is_narrow {
                    true => column.w_full(),
                    false => column
                        .flex_none()
                        .w(LIST_WIDTH)
                        .border_r_1()
                        .border_color(border),
                })
                .child(self.render_list(is_narrow, cx))
        });
        let side = shows_side.then(|| {
            let side = self.side(is_narrow, cx);
            div().flex_1().min_w_0().h_full().child(side)
        });
        div()
            .size_full()
            .flex()
            .children(list)
            .children(side)
            .into_any_element()
    }

    fn render_news(&self, news: &News, cx: &Context<Self>) -> impl IntoElement + use<> {
        let undo = news.undo.clone().map(|(change, notes)| {
            let undo = Button::new("undo-accepted", tr!("Undo"))
                .variant(ButtonVariant::Ghost)
                .size(ControlSize::Small)
                .disabled(self.is_answering)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.undo(change, notes.clone(), cx);
                }));
            div()
                .debug_selector(|| "memory.undo-last".into())
                .child(undo)
        });
        div()
            .debug_selector(|| "memory.news".into())
            .flex()
            .flex_none()
            .items_center()
            .gap(rems_from_px(8.))
            .px(rems_from_px(10.))
            .pb(rems_from_px(12.))
            .text_color(cx.theme().colors.text_secondary)
            .child(div().flex_1().min_w_0().child(news.text.clone()))
            .children(undo)
    }

    fn render_off(cx: &App) -> AnyElement {
        let settings = Button::new("settings", tr!("Open Settings"))
            .variant(ButtonVariant::Secondary)
            .on_click(|_, _, cx| open_settings(Some(settings_page::PAGE), cx));
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(rems_from_px(14.))
            .p(rems_from_px(20.))
            .text_center()
            .child(
                div()
                    .text_color(cx.theme().colors.text_secondary)
                    .child(tr!("Agents are off in this vault on this computer.").as_str()),
            )
            .child(settings)
            .into_any_element()
    }
}

struct News {
    text: SharedString,
    /// What takes it back, and in which notes.
    undo: Option<(ChangeId, Vec<VaultPath>)>,
}

/// How taking back a run ended. It can stop halfway, and what was taken back until then stays so.
struct RunAnswer {
    undone: usize,
    of: usize,
    kept: Vec<String>,
    error: Option<SharedString>,
}

impl RunAnswer {
    fn of(store: &Store, run: RunId, count: usize) -> Self {
        let (undone, kept, error) = match store.undo_run(run) {
            Ok(UndoneRun { changes, kept }) => (changes.len(), kept, None),
            Err(error) => {
                log::error!("a run could not be undone: {error}");
                let left = Self::left(store, run).unwrap_or(count);
                (count.saturating_sub(left), Default::default(), Some(error))
            }
        };
        Self {
            undone,
            of: count,
            kept: kept.iter().map(|path| name(path).to_owned()).collect(),
            error: error.as_ref().map(sentence),
        }
    }

    /// How many changes of the run are not undone.
    fn left(store: &Store, run: RunId) -> store::Result<usize> {
        let history = store.history(usize::MAX)?.into_iter().map(PastChange::new);
        let left = history.filter(|change| change.past.change.run == Some(run));
        Ok(left.filter(|change| !change.is_undone()).count())
    }

    fn news(&self) -> News {
        let result = match self.undone {
            0 => tr!("Nothing was undone.").to_string(),
            undone if undone < self.of => {
                tr!("Only {undone} of {all} changes are undone.", all = self.of)
            }
            undone => tr!(
                undone,
                one: "{undone} change is undone.",
                other: "{undone} changes are undone."
            ),
        };
        let text = match (&self.error, self.kept.is_empty()) {
            (Some(error), _) => format!("{result} {error}"),
            (None, true) => result,
            (None, false) => {
                let kept = quoted(&self.kept);
                tr!("{result} What changed since stays as it is: {kept}.")
            }
        };
        News {
            text: text.into(),
            undo: None,
        }
    }
}

impl EventEmitter<ItemEvent> for MemoryPage {}

impl Focusable for MemoryPage {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.list.focus_handle(cx)
    }
}

impl Item for MemoryPage {
    fn title(&self, _: &App) -> SharedString {
        tr!("Memory").into()
    }

    fn state(&self, _: &App) -> Value {
        json!({ "section": self.section.id() })
    }

    fn activated(&mut self, cx: &mut Context<Self>) {
        self.memory.update(cx, AgentMemory::refresh);
    }

    fn is_unsaved(&self, cx: &App) -> bool {
        let mut corrections = self.corrections.values();
        corrections.any(|correction| correction.is_changed(cx))
    }

    /// Only the person can say that a corrected text is right.
    fn flush(&mut self, cx: &mut Context<Self>) -> Task<Flushed> {
        Task::ready(match self.is_unsaved(cx) {
            true => Flushed::Unsaved,
            false => Flushed::Saved,
        })
    }

    fn abandon(&mut self, cx: &mut Context<Self>) {
        self.corrections.clear();
        cx.notify();
    }
}

impl Render for MemoryPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let is_narrow = self.is_narrow(window);
        let this = cx.weak_entity();
        let measure = canvas(
            move |bounds, _, cx| {
                this.update(cx, |this, cx| {
                    if this.width != bounds.size.width {
                        this.width = bounds.size.width;
                        cx.notify();
                    }
                })
                .ok();
            },
            |_, (), _, _| {},
        );
        let page = div()
            .debug_selector(|| "memory-page".into())
            .relative()
            .size_full()
            .flex()
            .child(measure.absolute().inset_0());
        let memory = self.memory.read(cx);
        if !memory.is_read() {
            return page;
        }
        if !memory.is_on() && !self.is_unsaved(cx) {
            return page.child(Self::render_off(cx));
        }
        let sections = div()
            .flex()
            .flex_none()
            .justify_center()
            .pt(rems_from_px(16.))
            .pb(rems_from_px(12.))
            .child(self.sections(cx));
        let content = match self.section {
            Section::Review => self.review_page(cx),
            Section::Memories | Section::History => self.list_and_side(is_narrow, cx),
        };
        page.flex_col()
            .child(sections)
            .children(self.render_problem(cx))
            .child(div().flex_1().min_h_0().child(content))
    }
}
