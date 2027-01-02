use gpui::{
    AnyElement, App, AppContext, ClickEvent, Context, Div, Entity, FontWeight, InteractiveElement,
    IntoElement, ParentElement, Role, SharedString, StatefulInteractiveElement, Styled, Window,
    div, prelude::FluentBuilder, relative,
};
use history_ui::{ChangeList, sheet};
use language::{Text, tr};
use markdown_ui::ReadingText;
use memory::{
    Status,
    store::{
        Action, Change, Doubt, OpenSuggestion, PastState, Stored, SuggestionReview, Unreviewed,
    },
};
use text_changes::Changes;
use ui::{
    Button, ButtonVariant, Icon, IconName, IconSize, Label, LabelSize, ThemeContext, Tone,
    rems_from_px,
};
use vault::VaultPath;

use super::{
    MemoryPage, WIDEST_TEXT,
    history::PastChange,
    rows::{Key, reviewed_text, said, suggested},
    words::{agent_name, author, body, kind_name, linked_name, name, split, title, when},
};
use crate::hunk_list::HunkList;

/// What the page shows about the selected row.
pub(super) enum Shown {
    Suggestion(Box<ShownSuggestion>),
    Unreviewed(Box<ShownUnreviewed>),
    Memory(Box<ShownMemory>),
    Change(Box<ShownChange>),
    Doubt(Box<Doubt>),
}

pub(super) struct ShownSuggestion {
    pub open: OpenSuggestion,
    pub review: SuggestionReview,
    pub hunks: HunkList,
    /// What changed since the agent read the note.
    pub since: Option<ChangeList>,
    pub shows_since: bool,
}

pub(super) struct ShownUnreviewed {
    pub memory: Unreviewed,
    pub content: Content,
    pub replaced: Vec<Replaced>,
}

pub(super) struct ShownMemory {
    pub stored: Stored,
    text: Entity<ReadingText>,
    replaced: Vec<Replaced>,
}

pub(super) struct ShownChange {
    pub change: PastChange,
    content: Content,
    replaced: Vec<Replaced>,
}

pub(super) enum Content {
    Text(Entity<ReadingText>),
    Changed(ChangeList),
}

/// A memory that another one took the place of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Replaced {
    title: SharedString,
    text: SharedString,
    /// The person decided that both are true.
    is_true: bool,
}

impl Replaced {
    fn by(change: &Change) -> impl Iterator<Item = Self> {
        change.others.iter().map(|note| {
            let title = name(&note.path);
            Self {
                text: body(note.before.as_deref().unwrap_or_default(), title)
                    .trim()
                    .to_owned()
                    .into(),
                title: title.to_owned().into(),
                is_true: change.action == Action::KeepBoth,
            }
        })
    }

    /// The text comes from the memories that are still there.
    pub fn from_links(links: &[String], memories: &[Stored]) -> Vec<Self> {
        let replaced = links.iter().map(|link| {
            let linked = linked_name(link);
            let mut memories = memories.iter();
            let found = memories.find(|other| name(&other.path).eq_ignore_ascii_case(linked));
            let text = found.map(|other| body(&other.text, &title(&other.memory, &other.path)));
            Self {
                title: linked.to_owned().into(),
                text: text.unwrap_or_default().trim().to_owned().into(),
                is_true: false,
            }
        });
        replaced.collect()
    }
}

fn reading(text: &str, window: &mut Window, cx: &mut Context<MemoryPage>) -> Entity<ReadingText> {
    let text = SharedString::from(text.trim_end().to_owned());
    cx.new(|cx| ReadingText::for_interface(text, window, cx))
}

impl ShownSuggestion {
    pub fn new(open: OpenSuggestion, earlier: Option<SuggestionReview>) -> Self {
        let suggestion = open.suggestion.clone();
        let review = match earlier {
            Some(earlier) => earlier.moved_to(suggestion),
            None => SuggestionReview::new(suggestion),
        };
        let since = open.divergence.as_ref().map(|divergence| {
            let before = open.suggestion.before.as_deref().unwrap_or_default();
            let current = divergence.current.as_deref().unwrap_or_default();
            ChangeList::new(Changes::between(before, current))
        });
        Self {
            hunks: HunkList::new(&review),
            review,
            open,
            since,
            shows_since: false,
        }
    }

    /// Why it cannot be accepted.
    pub fn obstacle(&self) -> Option<Text> {
        let divergence = self.open.divergence.as_ref()?;
        Some(match (&self.open.suggestion.before, &divergence.current) {
            (None, _) => {
                tr!(
                    "A note with this name exists now. It is as you left it, and nothing is \
                     written over it."
                )
            }
            (Some(_), None) => {
                tr!(
                    "The note is no longer in this place, so there is nothing to change. The \
                     suggestion stays until you dismiss it."
                )
            }
            (Some(_), Some(_)) => {
                tr!(
                    "The same lines changed after the agent read the note. The note is as you \
                     left it, and the suggestion can no longer be put in by itself."
                )
            }
        })
    }
}

impl ShownUnreviewed {
    pub fn new(memory: Unreviewed, window: &mut Window, cx: &mut Context<MemoryPage>) -> Self {
        let title = title(&memory.memory, &memory.path);
        let content = match reviewed_text(&memory) {
            Some(before) if memory.memory.status == Status::Active => {
                let changes = Changes::between(body(before, &title), body(&memory.text, &title));
                Content::Changed(ChangeList::new(changes))
            }
            _ => Content::Text(reading(body(&memory.text, &title), window, cx)),
        };
        let own = memory
            .changes
            .iter()
            .filter(|change| change.note.memory == Some(memory.memory.id));
        Self {
            replaced: own.flat_map(Replaced::by).collect(),
            content,
            memory,
        }
    }
}

impl ShownMemory {
    pub fn new(
        stored: Stored,
        replaced: Vec<Replaced>,
        window: &mut Window,
        cx: &mut Context<MemoryPage>,
    ) -> Self {
        let title = title(&stored.memory, &stored.path);
        Self {
            text: reading(body(&stored.text, &title), window, cx),
            replaced,
            stored,
        }
    }

    pub fn is_of(&self, stored: &Stored, replaced: &[Replaced]) -> bool {
        self.stored == *stored && self.replaced == replaced
    }
}

impl ShownChange {
    pub fn new(change: PastChange, window: &mut Window, cx: &mut Context<MemoryPage>) -> Self {
        let note = &change.past.change.note;
        let after = note.after.as_deref().unwrap_or_default();
        let content = match &note.before {
            Some(before)
                if !matches!(
                    change.past.change.action,
                    Action::Retire | Action::KeepOne | Action::KeepBoth
                ) =>
            {
                let changes = Changes::between(split(before).1, split(after).1);
                Content::Changed(ChangeList::new(changes))
            }
            _ => Content::Text(reading(body(after, &change.title), window, cx)),
        };
        Self {
            replaced: Replaced::by(&change.past.change).collect(),
            content,
            change,
        }
    }
}

impl Shown {
    pub fn title(&self) -> SharedString {
        match self {
            Self::Suggestion(shown) => name(&shown.open.suggestion.path).to_owned().into(),
            Self::Unreviewed(shown) => title(&shown.memory.memory, &shown.memory.path).into(),
            Self::Memory(shown) => title(&shown.stored.memory, &shown.stored.path).into(),
            Self::Change(shown) => shown.change.title.clone().into(),
            Self::Doubt(_) => tr!("Which one is true?").into(),
        }
    }

    /// Who did it, when, and what it is about.
    pub fn about(&self) -> SharedString {
        let parts = match self {
            Self::Suggestion(shown) => {
                let suggestion = &shown.open.suggestion;
                let folder = suggestion.path.parent().filter(|folder| !folder.is_root());
                vec![
                    Some(suggested(&shown.open)),
                    Some(when(suggestion.time)),
                    folder.map(|folder| folder.to_string()),
                ]
            }
            Self::Unreviewed(shown) => {
                let memory = &shown.memory.memory;
                let last = shown.memory.changes.last().map(|change| change.time);
                let project = memory.project.as_ref();
                vec![
                    Some(said(&shown.memory)),
                    last.or(memory.created).map(when),
                    project.cloned(),
                ]
            }
            Self::Memory(_) => Vec::new(),
            Self::Doubt(doubt) => {
                let agent = agent_name(doubt.new.memory.agent.as_ref());
                vec![Some(tr!(
                    "{agent} found that these two do not go together. Click the one that is true."
                ))]
            }
            Self::Change(shown) => {
                let change = &shown.change.past.change;
                vec![Some(author(change.agent.as_ref())), Some(when(change.time))]
            }
        };
        let parts: Vec<_> = parts.into_iter().flatten().collect();
        parts.join(" · ").into()
    }
}

/// The next question takes the place of the one that has its answer, so the second click of a double
/// click would answer what nobody has read.
pub(super) fn is_repeated(click: &ClickEvent) -> bool {
    click.click_count() > 1
}

/// Text over the content, as wide as it.
pub(super) fn line(text: impl Into<SharedString>) -> Div {
    div().flex_none().child(text.into())
}

pub(super) fn small(text: impl Into<SharedString>) -> Label {
    Label::new(text)
        .size(LabelSize::Small)
        .tone(Tone::Secondary)
}

/// A column of text that scrolls.
pub(super) fn scrolled(id: &'static str) -> gpui::Stateful<Div> {
    div()
        .id(id)
        .w_full()
        .min_h_0()
        .max_h_full()
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .gap(rems_from_px(20.))
}

pub(super) fn changed(changes: AnyElement, cx: &App) -> Div {
    sheet(cx).min_h_0().flex().flex_col().child(changes)
}

pub(super) fn replaced(label: Text, replaced: &[Replaced], cx: &App) -> Option<Div> {
    let colors = &cx.theme().colors;
    let (quiet, text) = (colors.text_secondary, colors.text_secondary);
    let sheets = replaced.iter().map(|old| {
        let words = (!old.text.is_empty())
            .then(|| div().text_color(text).line_clamp(4).child(old.text.clone()));
        sheet(cx)
            .px(rems_from_px(18.))
            .py(rems_from_px(14.))
            .child(
                div()
                    .when(!old.is_true, |title| title.line_through())
                    .text_color(quiet)
                    .child(Label::new(old.title.clone()).weight(FontWeight::MEDIUM)),
            )
            .children(words)
    });
    (!replaced.is_empty()).then(|| {
        div()
            .flex()
            .flex_col()
            .flex_none()
            .gap(rems_from_px(8.))
            .child(small(label))
            .children(sheets)
    })
}

impl MemoryPage {
    pub(super) fn side(&self, is_narrow: bool, cx: &Context<Self>) -> AnyElement {
        let parts = self.shown.as_ref().map(|shown| {
            (
                shown.title(),
                shown.about(),
                self.beside_title(shown, cx),
                self.content(shown, cx),
                self.footer(shown, cx),
            )
        });
        let back = is_narrow.then(|| {
            let back = Button::new("memory-back", tr!("Memory"))
                .variant(ButtonVariant::Ghost)
                .icon(IconName::ChevronLeft)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.is_open = false;
                    cx.notify();
                }));
            div().flex().flex_none().child(back)
        });
        let side = div()
            .size_full()
            .flex()
            .flex_col()
            .px(rems_from_px(if is_narrow { 20. } else { 40. }))
            .pt(rems_from_px(if is_narrow { 12. } else { 28. }))
            .pb(rems_from_px(16.));
        let Some((title, about, beside, content, footer)) = parts else {
            return side
                .children(back)
                .child(self.nothing(cx))
                .into_any_element();
        };
        let head = div()
            .flex()
            .flex_none()
            .flex_wrap()
            .items_end()
            .gap(rems_from_px(12.))
            .child(
                div()
                    .flex_1()
                    .min_w(rems_from_px(200.))
                    .child(
                        div()
                            .id("memory-item-title")
                            .text_size(rems_from_px(18.))
                            .line_height(relative(1.3))
                            .font_weight(FontWeight::SEMIBOLD)
                            .role(Role::Heading)
                            .child(title),
                    )
                    .children((!about.is_empty()).then(|| small(about))),
            )
            .children(beside);
        side.child(
            div()
                .size_full()
                .max_w(WIDEST_TEXT)
                .mx_auto()
                .flex()
                .flex_col()
                .gap(rems_from_px(20.))
                .children(back)
                .child(head)
                .child(div().flex_1().min_h_0().child(content))
                .child(footer),
        )
        .into_any_element()
    }

    /// What the page says when there is no row to show.
    pub(super) fn nothing(&self, cx: &App) -> AnyElement {
        let colors = &cx.theme().colors;
        let (icon, title, detail) = self.section.when_empty();
        let circle = div()
            .flex()
            .items_center()
            .justify_center()
            .size(rems_from_px(48.))
            .rounded_full()
            .bg(colors.fill_quiet)
            .child(Icon::new(icon).size(IconSize::Large));
        div()
            .debug_selector(|| "memory.nothing".into())
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(rems_from_px(10.))
            .text_center()
            .child(circle)
            .child(Label::new(title).weight(FontWeight::SEMIBOLD))
            .child(
                div()
                    .text_color(colors.text_secondary)
                    .child(detail.as_str()),
            )
            .into_any_element()
    }

    fn beside_title(&self, shown: &Shown, cx: &Context<Self>) -> Option<AnyElement> {
        let Shown::Change(shown) = shown else {
            return None;
        };
        let path = self.place_of(&shown.change.past.change.note);
        let open = self.open_button(path, tr!("Open Note"), ButtonVariant::Ghost, cx)?;
        Some(open.into_any_element())
    }

    pub(super) fn open_button(
        &self,
        path: VaultPath,
        label: Text,
        variant: ButtonVariant,
        cx: &Context<Self>,
    ) -> Option<Button> {
        self.has_note(&path, cx).then(|| {
            Button::new("open", label)
                .variant(variant)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.open_note(path.clone(), window, cx);
                }))
        })
    }

    fn content(&self, shown: &Shown, cx: &Context<Self>) -> AnyElement {
        match shown {
            Shown::Memory(shown) => scrolled("memory-text")
                .child(div().flex_none().child(shown.text.clone()))
                .child(Self::facts(&shown.stored))
                .children(replaced(tr!("Took the place of"), &shown.replaced, cx))
                .into_any_element(),
            Shown::Change(shown) => {
                let notice = match shown.change.past.state {
                    PastState::CanBeUndone => None,
                    PastState::Undone { at } => Some(tr!("Undone: {at}.", at = when(at))),
                    PastState::ChangedSince => Some(
                        tr!("The note changed since, so this change cannot be undone by itself.")
                            .to_string(),
                    ),
                };
                let label = match shown.change.past.change.action {
                    Action::KeepBoth => tr!("True as well"),
                    _ => tr!("Took the place of"),
                };
                let old = replaced(label, &shown.replaced, cx);
                Self::with_replaced(&shown.content, notice, old, cx)
            }
            _ => div().into_any_element(),
        }
    }

    fn with_replaced(
        content: &Content,
        notice: Option<String>,
        replaced: Option<Div>,
        cx: &App,
    ) -> AnyElement {
        let notice = notice.map(line);
        match content {
            Content::Text(text) => scrolled("memory-text")
                .children(notice)
                .child(div().flex_none().child(text.clone()))
                .children(replaced)
                .into_any_element(),
            Content::Changed(changes) => div()
                .size_full()
                .flex()
                .flex_col()
                .gap(rems_from_px(20.))
                .children(notice)
                .child(changed(
                    changes.view(tr!("Only its properties changed.")),
                    cx,
                ))
                .children(replaced)
                .into_any_element(),
        }
    }

    fn facts(stored: &Stored) -> Div {
        let memory = &stored.memory;
        let agent = memory.agent.as_ref();
        let writer = agent.map_or_else(
            || tr!("A person").to_string(),
            |agent| agent_name(Some(agent)),
        );
        let project = memory.project.clone();
        let is_reviewed = if memory.is_reviewed {
            tr!("Yes")
        } else {
            tr!("Not yet")
        };
        let facts = [
            (tr!("Kind"), kind_name(memory.kind).to_string()),
            (
                tr!("Project"),
                project.unwrap_or_else(|| tr!("Everywhere").to_string()),
            ),
            (tr!("Written by"), writer),
            (tr!("Reviewed"), is_reviewed.to_string()),
        ];
        let facts = facts.map(|(name, value)| {
            div()
                .flex()
                .items_center()
                .gap(rems_from_px(8.))
                .child(
                    div()
                        .w(rems_from_px(110.))
                        .flex_none()
                        .child(Label::new(name).tone(Tone::Secondary)),
                )
                .child(div().flex_1().min_w_0().child(Label::new(value)))
        });
        div()
            .flex()
            .flex_col()
            .flex_none()
            .gap(rems_from_px(10.))
            .children(facts)
    }

    /// The row of buttons, with what the page has to say at its start.
    pub(super) fn buttons(&self, first: Option<Div>, buttons: Vec<Div>, cx: &App) -> Div {
        let problem = self.problem.clone();
        let problem = problem.map(|problem| {
            div()
                .text_color(cx.theme().colors.error_text)
                .child(problem)
        });
        div()
            .flex()
            .flex_none()
            .flex_wrap()
            .items_center()
            .min_h(rems_from_px(32.))
            .gap(rems_from_px(8.))
            .children(first)
            .child(div().flex_1().min_w_0().children(problem))
            .children(buttons)
    }

    pub(super) fn button(
        &self,
        selector: &'static str,
        label: impl Into<SharedString>,
        variant: ButtonVariant,
        is_disabled: bool,
        on_click: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        cx: &Context<Self>,
    ) -> Div {
        let button = Button::new(selector, label)
            .variant(variant)
            .disabled(self.is_answering || is_disabled)
            .on_click(cx.listener(move |this, event, window, cx| {
                if !is_repeated(event) {
                    on_click(this, window, cx);
                }
            }));
        div().debug_selector(|| selector.into()).child(button)
    }

    fn footer(&self, shown: &Shown, cx: &Context<Self>) -> Div {
        match shown {
            Shown::Memory(shown) => {
                let path = shown.stored.path.clone();
                let doubt = self.memory.read(cx).inbox().doubt_about(&path);
                let key = doubt.map_or_else(|| Key::Unreviewed(path.clone()), Key::from);
                let waits = doubt.is_some() || !shown.stored.memory.is_reviewed;
                let review = waits.then(|| {
                    self.button(
                        "memory.review",
                        tr!("Review"),
                        ButtonVariant::Default,
                        false,
                        move |this, window, cx| this.review(key.clone(), window, cx),
                        cx,
                    )
                });
                let open = self.open_button(path, tr!("Open as Note"), ButtonVariant::Outline, cx);
                let open = open.map(|open| div().child(open));
                self.buttons(None, open.into_iter().chain(review).collect(), cx)
            }
            Shown::Change(shown) => {
                let past = &shown.change.past;
                let is_possible = past.state == PastState::CanBeUndone
                    && past
                        .change
                        .notes()
                        .all(|note| self.may_write_note(note, cx));
                let undo = is_possible.then(|| {
                    self.button(
                        "memory.undo",
                        tr!("Undo"),
                        ButtonVariant::Outline,
                        false,
                        |this, window, cx| this.undo_shown(window, cx),
                        cx,
                    )
                });
                self.buttons(None, undo.into_iter().collect(), cx)
            }
            _ => div(),
        }
    }
}
