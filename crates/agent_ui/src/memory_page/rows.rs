use gpui::{
    AnyElement, App, FontWeight, InteractiveElement, IntoElement, ParentElement, Role,
    SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder,
};
use language::tr;
use memory::{
    Kind, Status,
    store::{ChangeId, Doubt, OpenSuggestion, RunId, Stored, SuggestionId, Unreviewed},
};
use row_list::{Row, RowListEvent, RowPlace};
use search::plain_text;
use ui::{Button, ButtonVariant, ControlSize, Label, LabelSize, ThemeContext, Tone, rems_from_px};
use vault::VaultPath;

use super::{
    history::{PastChange, Run},
    words::{agent_name, author, body, first_line, kind_name, name, title, when},
};

/// What a row stands for. Memories go by their place, because a person can copy the note of one.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum Key {
    Suggestion(SuggestionId),
    Unreviewed(VaultPath),
    /// The memory that disagrees, and the other one.
    Doubt(VaultPath, VaultPath),
    Memory(VaultPath),
    Change(ChangeId),
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum PageRow {
    Run {
        id: Option<RunId>,
        agent: SharedString,
        time: SharedString,
        can_be_undone: bool,
    },
    Item {
        key: Key,
        name: SharedString,
        detail: SharedString,
        is_undone: bool,
        /// Nobody has reviewed it yet.
        is_new: bool,
    },
}

impl From<&Doubt> for Key {
    fn from(doubt: &Doubt) -> Self {
        Self::Doubt(doubt.new.path.clone(), doubt.old.path.clone())
    }
}

impl PageRow {
    fn item(key: Key, name: impl Into<SharedString>, detail: impl Into<SharedString>) -> Self {
        Self::Item {
            key,
            name: name.into(),
            detail: detail.into(),
            is_undone: false,
            is_new: false,
        }
    }

    pub fn suggestion(open: &OpenSuggestion) -> Self {
        let suggestion = &open.suggestion;
        let title = name(&suggestion.path).to_owned();
        Self::item(Key::Suggestion(suggestion.id), title, suggested(open))
    }

    pub fn unreviewed(unreviewed: &Unreviewed) -> Self {
        let title = title(&unreviewed.memory, &unreviewed.path);
        let key = Key::Unreviewed(unreviewed.path.clone());
        Self::item(key, title, said(unreviewed))
    }

    pub fn doubt(doubt: &Doubt) -> Self {
        let (new, old) = (&doubt.new, &doubt.old);
        let other = title(&old.memory, &old.path);
        Self::item(
            Key::from(doubt),
            title(&new.memory, &new.path),
            tr!("Disagrees with “{other}”"),
        )
    }

    /// For a text that the person typed about something that no longer waits: it has its answer, or its
    /// note is gone.
    pub fn correction(key: Key, title: SharedString) -> Self {
        let detail = tr!("No longer waits. Your text is still here");
        Self::item(key, title, detail)
    }

    fn memory(stored: &Stored) -> Self {
        let memory = &stored.memory;
        let title = title(memory, &stored.path);
        let text = plain_text(body(&stored.text, &title));
        let line = first_line(&text);
        let kind = kind_name(memory.kind);
        let detail = match line.is_empty() {
            true => kind.to_string(),
            false => format!("{kind} · {line}"),
        };
        Self::Item {
            key: Key::Memory(stored.path.clone()),
            name: title.into(),
            detail: detail.into(),
            is_undone: false,
            is_new: !memory.is_reviewed,
        }
    }

    pub fn memories(memories: &[Stored], kind: Option<Kind>) -> Vec<Self> {
        let memories = memories.iter().filter(|stored| {
            let memory = &stored.memory;
            memory.status == Status::Active && kind.is_none_or(|kind| kind == memory.kind)
        });
        memories.map(Self::memory).collect()
    }

    fn change(change: &PastChange) -> Self {
        let is_undone = change.is_undone();
        Self::Item {
            key: Key::Change(change.past.change.id),
            name: change.title.clone().into(),
            detail: change.detail().into(),
            is_undone,
            is_new: false,
        }
    }

    /// `may_undo` says whether the person may write any of the notes of a run.
    pub fn history(history: &[PastChange], may_undo: impl Fn(&Run) -> bool) -> Vec<Self> {
        let runs = Run::all(history).into_iter();
        let rows = runs.flat_map(|run| {
            let title = Self::Run {
                id: run.id,
                agent: author(run.agent()).into(),
                time: run.time().map(when).unwrap_or_default().into(),
                can_be_undone: run.can_be_undone() && may_undo(&run),
            };
            let changes = run.changes.into_iter().map(Self::change);
            std::iter::once(title).chain(changes)
        });
        rows.collect()
    }
}

/// What an agent asks for, as a sentence.
pub(super) fn suggested(open: &OpenSuggestion) -> String {
    let agent = agent_name(Some(&open.suggestion.agent));
    match (&open.divergence, &open.suggestion.before) {
        (Some(_), _) => tr!("{agent} suggested it, and the note changed since"),
        (None, None) => tr!("{agent} suggests a new note"),
        (None, Some(_)) => tr!("{agent} suggests a change"),
    }
}

/// What an agent did to a memory, as a sentence.
pub(super) fn said(unreviewed: &Unreviewed) -> String {
    let memory = &unreviewed.memory;
    let agent = agent_name(agent_of(unreviewed));
    match (memory.status, is_new(unreviewed)) {
        (Status::Superseded, _) => tr!("{agent} says it is no longer true"),
        (Status::Active, true) => match memory.kind {
            Kind::Decision => tr!("{agent} wrote a decision"),
            Kind::Preference => tr!("{agent} wrote a preference"),
            Kind::Fact => tr!("{agent} wrote a fact"),
            Kind::Procedure => tr!("{agent} wrote steps"),
        },
        (Status::Active, false) => match memory.kind {
            Kind::Decision => tr!("{agent} changed a decision"),
            Kind::Preference => tr!("{agent} changed a preference"),
            Kind::Fact => tr!("{agent} changed a fact"),
            Kind::Procedure => tr!("{agent} changed steps"),
        },
    }
}

fn agent_of(memory: &Unreviewed) -> Option<&memory::AgentName> {
    let mut changes = memory.changes.iter().rev();
    let agent = changes.find_map(|change| change.agent.as_ref());
    agent.or(memory.memory.agent.as_ref())
}

/// The text that the memory had when a person last saw it.
pub(super) fn reviewed_text(memory: &Unreviewed) -> Option<&str> {
    let first = memory.changes.first()?;
    let mut notes = first.notes();
    let note = notes.find(|note| note.memory == Some(memory.memory.id))?;
    note.before.as_deref()
}

pub(super) fn is_new(memory: &Unreviewed) -> bool {
    reviewed_text(memory).is_none()
}

impl Row for PageRow {
    type Key = Key;

    fn key(&self) -> Option<Key> {
        match self {
            Self::Run { .. } => None,
            Self::Item { key, .. } => Some(key.clone()),
        }
    }

    fn view(&self, place: RowPlace<Self>, _: &mut Window, cx: &mut App) -> AnyElement {
        let theme = cx.theme();
        let colors = &theme.colors;
        let index = place.index;
        match self {
            Self::Run {
                agent,
                time,
                can_be_undone,
                ..
            } => {
                let undo = can_be_undone.then(|| {
                    let undo = Button::new(("undo-all", index), tr!("Undo All"))
                        .variant(ButtonVariant::Ghost)
                        .size(ControlSize::Small)
                        .on_click(move |_, _, cx| place.emit(RowListEvent::Removed, cx));
                    div()
                        .debug_selector(|| "memory.undo-all".into())
                        .child(undo)
                });
                let small = |text: &SharedString| Label::new(text.clone()).size(LabelSize::Small);
                div()
                    .id("run")
                    .size_full()
                    .flex()
                    .flex_col()
                    .justify_end()
                    .pl(rems_from_px(10.))
                    .pb(rems_from_px(2.))
                    .role(Role::Heading)
                    .aria_label(format!("{agent}, {time}"))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .h(rems_from_px(26.))
                            .gap(rems_from_px(6.))
                            .child(small(agent).weight(FontWeight::MEDIUM))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(small(time).tone(Tone::Secondary)),
                            )
                            .children(undo),
                    )
                    .into_any_element()
            }
            Self::Item {
                name,
                detail,
                is_undone,
                is_new,
                ..
            } => {
                let is_selected = place.is_selected;
                let hover = colors.fill_quiet;
                let label = Label::new(name.clone()).weight(FontWeight::MEDIUM);
                let label = match is_undone {
                    true => div().line_through().child(label.tone(Tone::Secondary)),
                    false => div().child(label),
                };
                let detail_label = Label::new(detail.clone())
                    .size(LabelSize::Small)
                    .tone(Tone::Secondary);
                let dot = is_new.then(|| {
                    div()
                        .flex_none()
                        .size(rems_from_px(7.))
                        .rounded_full()
                        .bg(colors.accent)
                });
                let words = div()
                    .flex_1()
                    .min_w_0()
                    .child(label)
                    .children((!detail.is_empty()).then_some(detail_label));
                let state = match is_new {
                    true => tr!(", not reviewed").as_str(),
                    false => "",
                };
                div()
                    .id("item")
                    .debug_selector(|| format!("memory.row-{index}"))
                    .size_full()
                    .flex()
                    .items_center()
                    .gap(rems_from_px(10.))
                    .px(rems_from_px(10.))
                    .rounded(theme.metrics.row_radius)
                    .role(Role::ListItem)
                    .aria_label(format!("{name}, {detail}{state}"))
                    .aria_selected(is_selected)
                    .map(|row| match is_selected {
                        true => row.bg(colors.fill_selected),
                        false => row.hover(move |row| row.bg(hover)),
                    })
                    .on_click(move |_, window, cx| {
                        place.select(window, cx);
                        place.emit(RowListEvent::Opened, cx);
                    })
                    .child(words)
                    .children(dot)
                    .into_any_element()
            }
        }
    }
}
