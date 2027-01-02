//! Finding and replacing text in a note.

use crate::actions::{CloseFindBar, FIND_BAR_KEY_CONTEXT, FindNext, FindPrevious};
use editor::{
    Bias, BufferEvent, Editor, EditorEvent, FindError, FindOptions, FindQuery, Selection, Snapshot,
};
use gpui::{
    App, AppContext, Context, Entity, Focusable, InteractiveElement, IntoElement, ParentElement,
    Pixels, Rems, Render, SharedString, StatefulInteractiveElement, Styled, Subscription, Task,
    Window, div, prelude::FluentBuilder, px,
};
use language::{Text, tr};
use std::{ops::Range, sync::Arc, time::Duration};
use ui::{
    ActiveTheme, Button, ButtonVariant, Checkbox, ControlSize, FocusNext, FocusPrevious, IconName,
    Label, MenuItem, Popover, TextField, TextFieldEvent, ThemeContext, Tone, Tooltip, rems_from_px,
    spoken,
};

/// Notes up to this size are searched before the next frame.
const INLINE_LEN: usize = 64 * 1024;

/// How long a frame may wait for what a search finds in a larger note.
const WAIT: Duration = Duration::from_millis(4);

/// The space around a row of controls.
const ROW_PADDING: Pixels = px(8.);
/// The space at the sides of the bar, as the tabs above it have.
const MARGIN: Pixels = px(16.);
const RADIUS: Pixels = px(12.);

const FIELD_WIDTH: Rems = rems_from_px(320.);

type Matches = Arc<[Range<usize>]>;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Direction {
    Next,
    Previous,
}

/// The bar over a note that finds and replaces text. The matches are those that the editor marks,
/// and the current one is the editor's selection.
pub(crate) struct FindBar {
    editor: Entity<Editor>,
    text: Entity<TextField>,
    replacement: Entity<TextField>,
    options: FindOptions,
    is_open: bool,
    replaces: bool,
    /// What the text and the options were made into last.
    searched: (String, FindOptions),
    query: Result<Option<FindQuery>, FindError>,
    /// Where the search started that typing goes on with.
    origin: usize,
    /// How many matches were just replaced at once.
    replaced: Option<usize>,
    search: Option<Task<()>>,
    _subscriptions: [Subscription; 4],
}

impl FindBar {
    pub fn new(editor: Entity<Editor>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let text = cx.new(|cx| TextField::search(tr!("Find"), window, cx).placeholder(tr!("Find")));
        let replacement =
            cx.new(|cx| TextField::new(tr!("Replace"), window, cx).placeholder(tr!("Replace")));
        let buffer = editor.read(cx).buffer().clone();
        Self {
            _subscriptions: [
                cx.subscribe(&text, |this, _, event, cx| match event {
                    TextFieldEvent::Changed => this.search_as_typed(cx),
                    TextFieldEvent::Submitted => this.step(Direction::Next, cx),
                    TextFieldEvent::Cancelled | TextFieldEvent::Blurred => {}
                }),
                cx.subscribe(&replacement, |this, _, event, cx| {
                    if let TextFieldEvent::Submitted = event {
                        this.replace(cx);
                    }
                }),
                cx.subscribe(&buffer, |this, _, BufferEvent::Edited(_), cx| {
                    if this.is_open {
                        this.search(false, cx);
                    }
                }),
                cx.subscribe_in(&editor, window, |this, editor, event, window, cx| {
                    if *event == EditorEvent::SelectionsChanged && this.is_open {
                        if editor.focus_handle(cx).is_focused(window) {
                            this.origin = selected(editor.read(cx)).start;
                        }
                        cx.notify();
                    }
                }),
            ],
            editor,
            text,
            replacement,
            options: FindOptions::default(),
            is_open: false,
            replaces: false,
            searched: Default::default(),
            query: Ok(None),
            origin: 0,
            replaced: None,
            search: None,
        }
    }

    pub fn is_open(&self) -> bool {
        self.is_open
    }

    /// How much of the note's top the bar covers.
    pub fn height(&self, cx: &App) -> Pixels {
        let row = cx.theme().metrics.control_height + ROW_PADDING;
        match (self.is_open, self.shows_replacement(cx)) {
            (false, _) => Pixels::ZERO,
            (true, false) => row + ROW_PADDING * 2.,
            (true, true) => row * 2. + ROW_PADDING * 2.,
        }
    }

    fn shows_replacement(&self, cx: &App) -> bool {
        self.replaces && self.editor.read(cx).accepts_typing()
    }

    /// Opens the bar and searches for the selected text, or else for what was searched for last.
    pub fn open(&mut self, replaces: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.editor.focus_handle(cx).is_focused(window) {
            self.origin = selected(self.editor.read(cx)).start;
            if let Some(text) = selected_text(self.editor.read(cx)) {
                self.set_text(&text, cx);
            }
        }
        if self.text.read(cx).text(cx).is_empty()
            && let Some(text) = shared_text(cx)
        {
            self.set_text(&text, cx);
        }
        self.is_open = true;
        self.replaces = replaces;
        self.search(false, cx);
        window.focus(&self.text.focus_handle(cx), cx);
        cx.notify();
    }

    pub fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_open {
            return;
        }
        self.is_open = false;
        self.search = None;
        self.show_matches(Arc::default(), cx);
        window.focus(&self.editor.focus_handle(cx), cx);
        cx.notify();
    }

    pub fn use_selection(&mut self, cx: &mut Context<Self>) {
        let Some(text) = selected_text(self.editor.read(cx)) else {
            return;
        };
        self.set_text(&text, cx);
        self.share(cx);
        if self.is_open {
            self.search(false, cx);
        }
    }

    /// Changes the text without going to a match, as typing does.
    fn set_text(&mut self, text: &str, cx: &mut Context<Self>) {
        self.text.update(cx, |field, cx| field.set_text(text, cx));
        self.compile(cx);
    }

    fn set_options(&mut self, options: FindOptions, cx: &mut Context<Self>) {
        self.options = options;
        self.search_as_typed(cx);
    }

    fn search_as_typed(&mut self, cx: &mut Context<Self>) {
        if self.compile(cx) && self.is_open {
            self.search(true, cx);
        }
    }

    /// Reads the text and the options. Tells whether they are different from before.
    fn compile(&mut self, cx: &App) -> bool {
        let searched = (self.text.read(cx).text(cx), self.options);
        if self.searched == searched {
            return false;
        }
        self.query = FindQuery::new(&searched.0, self.options);
        self.searched = searched;
        self.replaced = None;
        true
    }

    /// Marks the matches in the note, and goes to the next one when asked to.
    fn search(&mut self, goes_to_match: bool, cx: &mut Context<Self>) {
        self.search = None;
        let Ok(Some(query)) = &self.query else {
            self.show_matches(Arc::default(), cx);
            return;
        };
        let query = query.clone();
        let (text, start) = self.searched_text(cx);
        let len = text.len();
        let find = {
            let text = text.clone();
            move || Matches::from(query.find(&text, start))
        };
        if len <= INLINE_LEN {
            self.finish_search(&text, find(), goes_to_match, cx);
            return;
        }
        let found = cx.background_spawn(async move { find() });
        match cx.foreground_executor().block_with_timeout(WAIT, found) {
            Ok(found) => self.finish_search(&text, found, goes_to_match, cx),
            Err(found) => {
                self.search = Some(cx.spawn(async move |this, cx| {
                    let found = found.await;
                    this.update(cx, |this, cx| {
                        this.finish_search(&text, found, goes_to_match, cx);
                    })
                    .unwrap_or_else(|error| log::debug!("the find bar is gone: {error}"));
                }));
            }
        }
    }

    /// The note, and where the part of it starts that is on the screen.
    fn searched_text(&self, cx: &App) -> (Snapshot, usize) {
        let editor = self.editor.read(cx);
        let start = editor.text_start().min(editor.snapshot().len());
        (editor.snapshot().clone(), start)
    }

    fn finish_search(
        &mut self,
        text: &Snapshot,
        found: Matches,
        goes_to_match: bool,
        cx: &mut Context<Self>,
    ) {
        self.editor
            .update(cx, |editor, cx| editor.set_matches(text, found, cx));
        if goes_to_match {
            let matches = self.editor.read(cx).matches();
            let next = matches.partition_point(|found| found.start < self.origin);
            let next = matches.get(next).or(matches.first()).cloned();
            if let Some(next) = next {
                self.select(next, cx);
            }
        }
        cx.notify();
    }

    fn show_matches(&mut self, matches: Matches, cx: &mut Context<Self>) {
        self.editor.update(cx, |editor, cx| {
            let text = editor.snapshot().clone();
            editor.set_matches(&text, matches, cx);
        });
        cx.notify();
    }

    fn select(&self, found: Range<usize>, cx: &mut Context<Self>) {
        self.editor.update(cx, |editor, cx| {
            editor.set_selections(Selection::new(found.start, found.end), cx);
        });
    }

    /// Goes to the next match or the one before, around the ends of the note. Works while the bar
    /// is closed too.
    pub fn step(&mut self, direction: Direction, cx: &mut Context<Self>) {
        if !self.is_open
            && let Some(text) = shared_text(cx)
        {
            self.set_text(&text, cx);
        }
        self.share(cx);
        let matches = if self.is_open {
            self.editor.read(cx).matches().clone()
        } else {
            self.found_now(cx)
        };
        let selected = selected(self.editor.read(cx));
        let found = match direction {
            Direction::Next => {
                let is_match = matches.binary_search_by(|found| order(found, &selected));
                let next = match is_match {
                    Ok(index) => index + 1,
                    Err(_) => matches.partition_point(|found| found.start < selected.start),
                };
                matches.get(next).or(matches.first())
            }
            Direction::Previous => {
                let next = matches.partition_point(|found| found.end <= selected.start);
                let previous = next.checked_sub(1).and_then(|index| matches.get(index));
                previous.or(matches.last())
            }
        };
        if let Some(found) = found.cloned() {
            self.origin = found.start;
            self.select(found, cx);
        }
        self.replaced = None;
        cx.notify();
    }

    fn found_now(&self, cx: &App) -> Matches {
        let Ok(Some(query)) = &self.query else {
            return Arc::default();
        };
        let (text, start) = self.searched_text(cx);
        query.find(&text, start).into()
    }

    /// Replaces the selected match and goes to the next one. Without a selected match it only goes
    /// to the next one.
    fn replace(&mut self, cx: &mut Context<Self>) {
        let editor = self.editor.read(cx);
        let selected = selected(editor);
        let matches = editor.matches().clone();
        let Ok(index) = matches.binary_search_by(|found| order(found, &selected)) else {
            self.step(Direction::Next, cx);
            return;
        };
        let next = matches[index + 1..].first().or(matches[..index].first());
        self.apply(std::slice::from_ref(&selected), cx, |changes| match next {
            Some(next) => {
                let start = changes.map_offset(next.start, Bias::Right);
                Selection::new(start, start + next.len())
            }
            None => Selection::caret(changes.map_offset(selected.end, Bias::Right)),
        });
    }

    fn replace_all(&mut self, cx: &mut Context<Self>) {
        let matches = self.found_now(cx);
        if matches.is_empty() {
            return;
        }
        let caret = selected(self.editor.read(cx)).end;
        self.apply(&matches, cx, |changes| {
            Selection::caret(changes.map_offset(caret, Bias::Right))
        });
        self.replaced = Some(matches.len());
        cx.notify();
    }

    /// Gives the note the focus when no match is left, so that the undo key brings the text back.
    fn leave_when_done(&self, window: &mut Window, cx: &mut App) {
        let editor = self.editor.read(cx);
        if editor.matches().is_empty() {
            window.focus(&editor.focus_handle(cx), cx);
        }
    }

    fn apply(
        &mut self,
        matches: &[Range<usize>],
        cx: &mut Context<Self>,
        after: impl FnOnce(&editor::ChangeSet) -> Selection,
    ) {
        let Ok(Some(query)) = &self.query else {
            return;
        };
        let with = self.replacement.read(cx).text(cx);
        let line_ending = self.editor.read(cx).buffer().read(cx).line_ending();
        self.replaced = None;
        let replaced = self.editor.update(cx, |editor, cx| {
            let changes = query.replace(editor.snapshot(), matches, &with, line_ending)?;
            let changes = editor.fit_changes(&changes, cx)?;
            let after = after(&changes);
            editor.apply(changes, after, cx)
        });
        if let Err(error) = replaced {
            log::error!("cannot replace what was found: {error}");
        }
    }

    /// Lets other apps find the same text, as apps on macOS do.
    #[cfg(target_os = "macos")]
    fn share(&self, cx: &App) {
        if !self.searched.0.is_empty() {
            let text = self.searched.0.clone();
            cx.write_to_find_pasteboard(gpui::ClipboardItem::new_string(text));
        }
    }

    #[cfg(not(target_os = "macos"))]
    fn share(&self, _: &App) {}

    /// The tab key goes from one field to the other. Elsewhere it goes through every control.
    fn move_focus(
        &self,
        from: &Entity<TextField>,
        to: &Entity<TextField>,
        window: &mut Window,
        cx: &mut App,
    ) {
        if self.shows_replacement(cx) && from.focus_handle(cx).is_focused(window) {
            window.focus(&to.focus_handle(cx), cx);
        } else {
            cx.propagate();
        }
    }

    fn status(&self, cx: &App) -> Option<(SharedString, Tone)> {
        if let Some(replaced) = self.replaced {
            return Some((tr!("{replaced} replaced").into(), Tone::Muted));
        }
        match &self.query {
            Ok(None) => return None,
            Ok(Some(_)) => {}
            Err(_) => return Some((tr!("Invalid expression").into(), Tone::Error)),
        }
        let editor = self.editor.read(cx);
        let matches = editor.matches();
        if matches.is_empty() {
            let is_waiting = self.search.is_some();
            return (!is_waiting).then(|| (tr!("Not found").into(), Tone::Muted));
        }
        let selected = selected(editor);
        let status = match matches.binary_search_by(|found| order(found, &selected)) {
            Ok(index) => tr!(
                "{number} of {count}",
                number = index + 1,
                count = matches.len()
            ),
            Err(_) => tr!("{count} found", count = matches.len()),
        };
        Some((status.into(), Tone::Muted))
    }

    fn options_menu(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let options = self.options;
        let is_changed = options != FindOptions::default();
        let button = Button::icon_only(
            "find-options",
            IconName::MoreHorizontal,
            tr!("Find Options"),
        )
        .size(ControlSize::Small)
        .pressed(is_changed);
        let bar = cx.weak_entity();
        Popover::menu(button, move |menu, _, _| {
            let choice = |label: Text, is_on: bool, options: FindOptions| {
                let bar = bar.clone();
                MenuItem::new(label, move |_, cx| {
                    bar.update(cx, |bar, cx| bar.set_options(options, cx))
                        .unwrap_or_else(|error| log::debug!("the find bar is gone: {error}"));
                })
                .checked(is_on)
            };
            menu.item(choice(
                tr!("Match Case"),
                options.matches_case,
                FindOptions {
                    matches_case: !options.matches_case,
                    ..options
                },
            ))
            .item(choice(
                tr!("Whole Words"),
                options.whole_words,
                FindOptions {
                    whole_words: !options.whole_words,
                    ..options
                },
            ))
            .item(choice(
                tr!("Regular Expression"),
                options.is_regex,
                FindOptions {
                    is_regex: !options.is_regex,
                    ..options
                },
            ))
        })
    }

    fn find_row(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let has_matches = !self.editor.read(cx).matches().is_empty();
        let step = |id, icon, label: Text, direction| {
            let action: Box<dyn gpui::Action> = match direction {
                Direction::Next => Box::new(FindNext),
                Direction::Previous => Box::new(FindPrevious),
            };
            Button::icon_only(id, icon, label)
                .size(ControlSize::Small)
                .tooltip(Tooltip::new(label).action(action))
                .disabled(!has_matches)
                .on_click(cx.listener(move |this, _, _, cx| this.step(direction, cx)))
        };
        let problem = self.query.as_ref().err().map(ToString::to_string);
        let status = self.status(cx);
        let words = status.as_ref().map(|(status, _)| status.clone());
        let status = status.map(|(status, tone)| {
            div()
                .id("find-status")
                .flex_none()
                .child(Label::new(status).tone(tone))
                .when_some(problem, |status, problem| {
                    status.tooltip(Tooltip::new(problem).build())
                })
        });
        let accepts_typing = self.editor.read(cx).accepts_typing();
        row()
            .child(field(&self.text))
            .child(self.options_menu(cx))
            .children(status)
            .children(words.map(|words| spoken("find-words", words)))
            .child(div().flex_1())
            .child(step(
                "find-previous",
                IconName::ChevronLeft,
                tr!("Previous Match"),
                Direction::Previous,
            ))
            .child(step(
                "find-next",
                IconName::ChevronRight,
                tr!("Next Match"),
                Direction::Next,
            ))
            .when(accepts_typing, |row| {
                row.child(
                    Checkbox::new("find-replaces", tr!("Replace"), self.replaces).on_toggle(
                        cx.processor(|this: &mut Self, replaces, _, cx| {
                            this.replaces = replaces;
                            cx.notify();
                        }),
                    ),
                )
            })
            .child(
                Button::icon_only("find-done", IconName::Close, tr!("Close"))
                    .size(ControlSize::Small)
                    .on_click(cx.listener(|this, _, window, cx| this.close(window, cx))),
            )
    }

    fn replacement_row(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let is_empty = self.editor.read(cx).matches().is_empty();
        let button = |id, label: Text| {
            Button::new(id, label)
                .variant(ButtonVariant::Secondary)
                .size(ControlSize::Small)
                .disabled(is_empty)
        };
        row()
            .child(field(&self.replacement))
            .child(button("replace", tr!("Replace")).on_click(cx.listener(
                |this, _, window, cx| {
                    this.replace(cx);
                    this.leave_when_done(window, cx);
                },
            )))
            .child(
                button("replace-all", tr!("Replace All")).on_click(cx.listener(
                    |this, _, window, cx| {
                        this.replace_all(cx);
                        this.leave_when_done(window, cx);
                    },
                )),
            )
    }
}

/// Selections and matches compare by both ends, so that only the same range is equal.
fn order(found: &Range<usize>, selected: &Range<usize>) -> std::cmp::Ordering {
    (found.start, found.end).cmp(&(selected.start, selected.end))
}

fn selected(editor: &Editor) -> Range<usize> {
    editor.selections().primary().range()
}

/// The selected text, when there is some and it does not go over the end of a line.
fn selected_text(editor: &Editor) -> Option<String> {
    let text = editor.snapshot().slice(selected(editor));
    let is_searched = !text.is_empty() && !text.contains(['\n', '\r']);
    is_searched.then(|| text.into_owned())
}

/// What the user searched for last in any app.
#[cfg(target_os = "macos")]
fn shared_text(cx: &App) -> Option<String> {
    let text = cx.read_from_find_pasteboard()?.text()?;
    (!text.is_empty() && !text.contains(['\n', '\r'])).then_some(text)
}

#[cfg(not(target_os = "macos"))]
fn shared_text(_: &App) -> Option<String> {
    None
}

fn row() -> gpui::Div {
    div().flex().items_center().gap(rems_from_px(8.))
}

fn field(field: &Entity<TextField>) -> impl IntoElement + use<> {
    div()
        .flex_1()
        .min_w(rems_from_px(120.))
        .max_w(FIELD_WIDTH)
        .child(field.clone())
}

impl Render for FindBar {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme: &ActiveTheme = cx.theme();
        div()
            .id("find-bar")
            .key_context(FIND_BAR_KEY_CONTEXT)
            .occlude()
            .w_full()
            .h(self.height(cx))
            .px(MARGIN)
            .pb(ROW_PADDING)
            .bg(theme.colors.background)
            .on_action(cx.listener(|this, _: &CloseFindBar, window, cx| this.close(window, cx)))
            .on_action(cx.listener(|this, _: &FocusNext, window, cx| {
                this.move_focus(&this.text, &this.replacement, window, cx);
            }))
            .on_action(cx.listener(|this, _: &FocusPrevious, window, cx| {
                this.move_focus(&this.replacement, &this.text, window, cx);
            }))
            .child(
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .gap(ROW_PADDING)
                    .p(ROW_PADDING)
                    .rounded(RADIUS)
                    .bg(theme.colors.fill_quiet)
                    .child(self.find_row(cx))
                    .when(self.shows_replacement(cx), |bar| {
                        bar.child(self.replacement_row(cx))
                    }),
            )
    }
}
