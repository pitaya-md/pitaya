//! The list of suggestions at the caret.

use crate::{
    LivePreview,
    over_text::{WINDOW_MARGIN, over_text},
    suggest::{Accept, Suggestion, SuggestionSource, Suggestions, Typed},
};
use editor::{
    Bias, Buffer, BufferEvent, ChangeSet, EditError, EditKind, Editor, EditorEvent, Origin,
    Selection, actions as edit,
};
use futures::FutureExt;
use gpui::{
    Action, Anchor, AnyElement, App, Bounds, Context, Div, Entity, Focusable, InteractiveElement,
    IntoElement, MouseButton, ParentElement, Pixels, Rems, Render, Role, ScrollHandle,
    StatefulInteractiveElement, Styled, Subscription, Task, Window, anchored, deferred, div, point,
    px,
};
use std::{
    ops::Range,
    rc::{Rc, Weak},
};
use ui::{
    Label, LabelSize, ListRow, ListRowKind, MENU_INSET, ThemeContext, Tone, menu_surface,
    rems_from_px,
};

const MIN_WIDTH: Rems = rems_from_px(220.);
const MAX_WIDTH: Rems = rems_from_px(420.);
const MAX_DETAIL_WIDTH: Rems = rems_from_px(160.);
/// What a row has around its content.
const ROW_INSET: Pixels = px(10.);
const MAX_ROWS: usize = 9;
/// The space between the list and the line that it belongs to.
const GAP: Pixels = px(4.);

pub(crate) struct SuggestionList {
    editor: Entity<Editor>,
    preview: Option<Entity<LivePreview>>,
    sources: Vec<Weak<dyn SuggestionSource>>,
    open: Option<Open>,
    /// Sources that have not answered yet.
    asked: Option<Asked>,
    /// Where the list was closed with Escape. It stays closed there.
    dismissed: Option<usize>,
    scroll: ScrollHandle,
    _subscriptions: [Subscription; 2],
}

struct Open {
    suggestions: Suggestions,
    selected: Option<usize>,
}

struct Asked {
    caret: usize,
    /// A key that was pressed while the list was out of date. It counts for the next one.
    held: Option<Box<dyn Action>>,
    _task: Task<()>,
}

impl SuggestionList {
    pub fn new(
        editor: Entity<Editor>,
        preview: Option<Entity<LivePreview>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let buffer = editor.read(cx).buffer().clone();
        Self {
            _subscriptions: [
                cx.subscribe_in(&buffer, window, Self::text_changed),
                cx.subscribe(&editor, |this, _, event, cx| match event {
                    EditorEvent::SelectionsChanged => {
                        if this.is_active() && !this.is_caret_in_place(cx) {
                            this.close(cx);
                        }
                    }
                    EditorEvent::Blurred => this.close(cx),
                    EditorEvent::Focused | EditorEvent::ViewportChanged(_) => {}
                }),
            ],
            editor,
            preview,
            sources: Vec::new(),
            open: None,
            asked: None,
            dismissed: None,
            scroll: ScrollHandle::new(),
        }
    }

    pub fn add_source(&mut self, source: &Rc<dyn SuggestionSource>) {
        self.sources.push(Rc::downgrade(source));
    }

    pub fn open(&self) -> Option<&Suggestions> {
        self.open.as_ref().map(|open| &open.suggestions)
    }

    fn is_active(&self) -> bool {
        self.open.is_some() || self.asked.is_some()
    }

    /// The caret, when it is the only one and the keyboard writes there.
    fn caret(&self, cx: &App) -> Option<usize> {
        let editor = self.editor.read(cx);
        let mut selections = editor.selections().iter();
        let caret = selections.next().filter(Selection::is_caret)?.head;
        (selections.next().is_none() && editor.inserts_typing()).then_some(caret)
    }

    fn is_caret_in_place(&self, cx: &App) -> bool {
        let Some(caret) = self.caret(cx) else {
            return false;
        };
        if let Some(asked) = &self.asked {
            return asked.caret == caret;
        }
        self.open.as_ref().is_none_or(|open| {
            let range = &open.suggestions.range;
            range.start < caret && caret <= range.end
        })
    }

    fn text_changed(
        &mut self,
        _: &Entity<Buffer>,
        BufferEvent::Edited(edited): &BufferEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let asks = match edited.origin {
            Origin::Edit(EditKind::Typing) => true,
            Origin::Edit(EditKind::Deleting) | Origin::Others => self.is_active(),
            Origin::Edit(EditKind::Other) | Origin::Undo | Origin::Redo => false,
        };
        let is_focused = self.editor.focus_handle(cx).is_focused(window);
        // What an input method is still composing is not text yet. The list waits meanwhile.
        if is_focused && self.editor.read(cx).is_composing() {
            return;
        }
        match self.caret(cx).filter(|_| asks && is_focused) {
            Some(caret) => self.ask(caret, window, cx),
            None => self.close(cx),
        }
    }

    fn ask(&mut self, caret: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.asked = None;
        let document = self.preview.as_ref().and_then(|preview| {
            let preview = preview.read(cx);
            preview.document().cloned()
        });
        let text = self.editor.read(cx).snapshot().clone();
        let typed = Typed::new(text, caret, document);
        self.sources.retain(|source| source.strong_count() > 0);
        let sources: Vec<_> = self.sources.iter().filter_map(Weak::upgrade).collect();
        let mut sources = sources.into_iter();
        while let Some(source) = sources.next() {
            let mut answer = source.suggest(&typed, cx);
            match (&mut answer).now_or_never() {
                Some(None) => {}
                Some(Some(suggestions)) => return self.show(Some(suggestions), window, cx),
                None => {
                    let rest = sources.collect::<Vec<_>>();
                    let task = cx.spawn_in(window, async move |this, cx| {
                        let mut suggestions = answer.await;
                        for source in rest {
                            if suggestions.is_some() {
                                break;
                            }
                            let answer = cx.update(|_, cx| source.suggest(&typed, cx));
                            let Ok(answer) = answer else {
                                return;
                            };
                            suggestions = answer.await;
                        }
                        this.update_in(cx, |this, window, cx| this.show(suggestions, window, cx))
                            .unwrap_or_else(|error| log::debug!("the note is closed: {error}"));
                    });
                    self.asked = Some(Asked {
                        caret,
                        held: None,
                        _task: task,
                    });
                    return;
                }
            }
        }
        self.show(None, window, cx);
    }

    fn show(
        &mut self,
        suggestions: Option<Suggestions>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let held = self.asked.take().and_then(|asked| asked.held);
        let start = suggestions
            .as_ref()
            .map(|suggestions| suggestions.range.start);
        if start != self.dismissed {
            self.dismissed = None;
        }
        self.open = suggestions
            .filter(|suggestions| self.dismissed.is_none() && !suggestions.items.is_empty())
            .map(|suggestions| Open {
                selected: suggestions.selects_first.then_some(0),
                suggestions,
            });
        self.scroll.scroll_to_item(0);
        cx.notify();
        if let Some(key) = held
            && !self.press(&*key, window, cx)
        {
            window.dispatch_action(key, cx);
        }
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        if self.is_active() {
            self.open = None;
            self.asked = None;
            cx.notify();
        }
    }

    fn select(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(open) = &mut self.open
            && open.selected != Some(index)
        {
            open.selected = Some(index);
            self.scroll.scroll_to_item(index);
            cx.notify();
        }
    }

    /// Does what a key means to the open list, and says whether it means anything.
    fn press(&mut self, key: &dyn Action, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(open) = &self.open else {
            return false;
        };
        if self.editor.read(cx).is_composing() {
            return false;
        }
        let key = key.as_any();
        let count = open.suggestions.items.len();
        let selected = open.selected;
        if key.is::<edit::KeepPrimarySelection>() {
            self.dismissed = Some(open.suggestions.range.start);
            self.close(cx);
            return true;
        }
        if key.is::<edit::MoveDown>() {
            self.select(selected.map_or(0, |index| (index + 1) % count), cx);
            return true;
        }
        if key.is::<edit::MoveUp>() {
            let last = count - 1;
            self.select(selected.map_or(last, |index| (index + last) % count), cx);
            return true;
        }
        let is_tab = key.is::<edit::InsertTab>();
        let Some(index) = selected.or(is_tab.then_some(0)) else {
            return false;
        };
        if let Some(asked) = &mut self.asked {
            asked.held = Some(if is_tab {
                Box::new(edit::InsertTab)
            } else {
                Box::new(edit::InsertNewline)
            });
            return true;
        }
        self.accept(index, window, cx);
        true
    }

    fn accept(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = self.open.take() else {
            return;
        };
        self.close(cx);
        cx.notify();
        let Suggestions {
            range, mut items, ..
        } = open.suggestions;
        if index >= items.len() {
            return;
        }
        let Suggestion { accept, .. } = items.swap_remove(index);
        let editor = self.editor.clone();
        // An action may reach the view that this list is a part of.
        window.defer(cx, move |window, cx| {
            let result = match accept {
                Accept::Insert(text) => replace(&editor, range, &text, Vec::new(), cx),
                Accept::InsertWith(text, more) => replace(&editor, range, &text, more, cx),
                Accept::Action(action) => {
                    let buffer = editor.read(cx).buffer().clone();
                    buffer.update(cx, |buffer, _| buffer.start_undo_group());
                    let result = replace(&editor, range, "", Vec::new(), cx);
                    // The preview hears of the change before the action asks it for the note.
                    window.defer(cx, move |window, cx| {
                        let focus = editor.focus_handle(cx);
                        focus.dispatch_action(&*action, window, cx);
                        buffer.update(cx, |buffer, _| buffer.end_undo_group());
                    });
                    result
                }
                Accept::Run(run) => {
                    run(range, window, cx);
                    Ok(())
                }
            };
            result.unwrap_or_else(|error| log::error!("cannot take the suggestion: {error}"));
        });
    }

    /// Takes the keys of the list from the editor in `root` while the list is open.
    pub fn with_keys(root: Div, list: &Entity<Self>) -> Div {
        macro_rules! take {
            ($root:expr; $($action:ty),*) => {
                $root$(.capture_action({
                    let list = list.clone();
                    move |key: &$action, window: &mut Window, cx: &mut App| {
                        if list.update(cx, |list, cx| list.press(key, window, cx)) {
                            cx.stop_propagation();
                        }
                    }
                }))*
            };
        }
        take!(
            root;
            edit::MoveUp,
            edit::MoveDown,
            edit::InsertNewline,
            edit::InsertTab,
            edit::KeepPrimarySelection
        )
    }

    /// The list, placed at the caret.
    pub fn layer(list: &Entity<Self>) -> impl IntoElement + use<> {
        let list = list.clone();
        over_text(move |window, cx| Self::place(&list, window, cx))
    }

    fn place(list: &Entity<Self>, window: &Window, cx: &App) -> Option<AnyElement> {
        let this = list.read(cx);
        let open = this.open.as_ref()?;
        let start = open.suggestions.range.start;
        let line = this.editor.read(cx).caret_bounds(start, Bias::Right)?;
        let height = height_of(open.suggestions.items.len(), cx);
        let (anchor, y) = place_beside(line, height, window.viewport_size().height);
        let place = anchored()
            .anchor(anchor)
            .position(point(
                line.left() - MENU_INSET - cx.theme().metrics.scaled(ROW_INSET),
                y,
            ))
            .snap_to_window_with_margin(WINDOW_MARGIN);
        Some(
            deferred(place.child(list.clone()))
                .with_priority(1)
                .into_any_element(),
        )
    }
}

fn height_of(rows: usize, cx: &App) -> Pixels {
    ListRow::height(false, cx) * rows.min(MAX_ROWS) as f32 + MENU_INSET * 2.
}

/// Below the line, or above it when only that side has the room.
fn place_beside(line: Bounds<Pixels>, height: Pixels, window_height: Pixels) -> (Anchor, Pixels) {
    let below = line.bottom() + GAP;
    let above = line.top() - GAP;
    let fits_below = below + height + WINDOW_MARGIN <= window_height;
    if fits_below || above - height < WINDOW_MARGIN {
        (Anchor::TopLeft, below)
    } else {
        (Anchor::BottomLeft, above)
    }
}

pub(crate) fn replace(
    editor: &Entity<Editor>,
    range: Range<usize>,
    text: &str,
    more: Vec<(Range<usize>, String)>,
    cx: &mut App,
) -> Result<(), EditError> {
    editor.update(cx, |editor, cx| {
        let end = range.end;
        let edits = std::iter::once((range, text.to_owned())).chain(more);
        let changes = ChangeSet::new(editor.snapshot(), edits)?;
        let caret = changes.map_offset(end, Bias::Right);
        editor.apply(changes, Selection::caret(caret), cx)
    })
}

impl Render for SuggestionList {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let surface = menu_surface(div().id("suggestions"), cx)
            .occlude()
            .role(Role::ListBox)
            .min_w(MIN_WIDTH)
            .max_w(MAX_WIDTH)
            .max_h(height_of(MAX_ROWS, cx))
            .overflow_y_scroll()
            .track_scroll(&self.scroll);
        let Some(open) = &self.open else {
            return surface;
        };
        let rows = open.suggestions.items.iter().enumerate();
        surface.children(rows.map(|(index, item)| {
            let mut row = ListRow::new(("suggestion", index), item.label.clone())
                .kind(ListRowKind::Command)
                .highlights(item.highlights.clone())
                .selected(open.selected == Some(index));
            if let Some(icon) = item.icon.clone() {
                row = row.icon(icon);
            }
            if let Some(detail) = &item.detail {
                let detail = Label::new(detail.clone())
                    .size(LabelSize::Small)
                    .tone(Tone::Muted);
                row = row.end(div().max_w(MAX_DETAIL_WIDTH).child(detail));
            }
            div()
                .id(("suggestion-area", index))
                .debug_selector(|| format!("suggestion-{index}"))
                // The focus stays in the text.
                .on_mouse_down(MouseButton::Left, |_, window, cx| {
                    window.prevent_default();
                    cx.stop_propagation();
                })
                .on_mouse_move(cx.listener(move |this, _, _, cx| this.select(index, cx)))
                .on_click(cx.listener(move |this, _, window, cx| {
                    // The rows are out of date while an answer is on its way.
                    if this.asked.is_none() {
                        this.accept(index, window, cx);
                    }
                }))
                .child(row)
        }))
    }
}
