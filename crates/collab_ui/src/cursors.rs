use std::time::{Duration, Instant};

use collab::{Color, Person, Selection};
use editor::{Bias, Decoration, DecorationSet, EditorEvent, MarkStyle, Snapshot, Widget};
use gpui::{
    App, AppContext, Context, Entity, Focusable, Hsla, InteractiveElement, IntoElement,
    ParentElement, SharedString, Styled, Subscription, Task, Window, div, px, rgb, size, white,
};
use rustc_hash::FxHashMap;
use workspace::{NoteView, ShownNote};

use crate::LiveNote;

/// How long a cursor shows its name after it moved.
const NAMED_FOR: Duration = Duration::from_secs(3);

pub(crate) fn hsla(Color(color): Color) -> Hsla {
    rgb(color).into()
}

/// The cursors and selections of the others in one view of a note.
pub struct Cursors {
    note: ShownNote,
    live: Entity<LiveNote>,
    /// The places of the others are in this text.
    text: Snapshot,
    moved: FxHashMap<String, (Selection, Instant)>,
    shown: Vec<Cursor>,
    unname: Task<()>,
    _subscriptions: [Subscription; 2],
}

#[derive(Clone, PartialEq)]
struct Cursor {
    person: Person,
    selection: Selection,
    is_named: bool,
}

impl Cursors {
    pub(crate) fn attach(note: ShownNote, window: &mut Window, cx: &mut App) -> Entity<Self> {
        let live = LiveNote::of(&note.vault, &note.document, cx);
        let view = note.writing.entity_id();
        live.update(cx, |live, cx| live.set_seen(view, true, cx));
        let workspace = note.workspace.upgrade();
        let editor = note.preview.read(cx).editor().clone();
        cx.new(|cx| {
            if let Some(workspace) = workspace {
                cx.observe(&workspace, move |this: &mut Self, workspace, cx| {
                    let is_seen = workspace.read(cx).panes().any(|pane| {
                        let shown = pane.read(cx).active_item();
                        let shown = shown.and_then(|item| item.downcast::<NoteView>());
                        shown.is_some_and(|shown| *shown.read(cx).writing() == this.note.writing)
                    });
                    this.live
                        .update(cx, |live, cx| live.set_seen(view, is_seen, cx));
                })
                .detach();
            }
            cx.on_release(move |this: &mut Self, cx| {
                this.live
                    .update(cx, |live, cx| live.set_seen(view, false, cx));
            })
            .detach();
            let mut this = Self {
                _subscriptions: [
                    cx.observe(&live, |this: &mut Self, _, cx| this.show(cx)),
                    cx.subscribe_in(&editor, window, |this, _, event, window, cx| {
                        if matches!(event, EditorEvent::SelectionsChanged | EditorEvent::Focused) {
                            this.tell_place(window, cx);
                        }
                    }),
                ],
                text: editor.read(cx).buffer().read(cx).snapshot(),
                note,
                live,
                moved: FxHashMap::default(),
                shown: Vec::new(),
                unname: Task::ready(()),
            };
            this.show(cx);
            this
        })
    }

    /// Only the view that the person writes in says where they are.
    fn tell_place(&self, window: &Window, cx: &mut Context<Self>) {
        let editor = self.note.preview.read(cx).editor().read(cx);
        if !editor.focus_handle(cx).is_focused(window) {
            return;
        }
        let primary = editor.selections().primary();
        let selection = Selection {
            anchor: primary.anchor,
            head: primary.head,
        };
        self.live.update(cx, |live, cx| live.select(selection, cx));
    }

    fn show(&mut self, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        let people = self.live.read(cx).people();
        let editor = self.note.preview.read(cx).editor().clone();
        let buffer = editor.read(cx).buffer().read(cx);
        let changes = buffer.changes_since(&self.text);
        self.text = buffer.snapshot();
        let follow = |offset| changes.map_offset(offset, Bias::Left);
        self.moved
            .retain(|id, _| people.iter().any(|person| person.peer.client_id == *id));
        let mut cursors = Vec::new();
        for person in people {
            let Some(selection) = person.selection else {
                continue;
            };
            let id = person.peer.client_id.clone();
            let moved = self.moved.entry(id).or_insert((selection, now));
            moved.0 = Selection {
                anchor: follow(moved.0.anchor),
                head: follow(moved.0.head),
            };
            if moved.0 != selection {
                *moved = (selection, now);
            }
            cursors.push(Cursor {
                is_named: now < moved.1 + NAMED_FOR,
                person,
                selection,
            });
        }
        if cursors == self.shown {
            return;
        }
        let decorations = cursors.iter().flat_map(Cursor::decorations);
        match DecorationSet::new(&self.text, decorations) {
            Ok(decorations) => editor.update(cx, |editor, cx| {
                editor.set_decorations(self.note.layer, decorations, cx);
            }),
            Err(error) => log::error!("the cursors of the others cannot show: {error}"),
        }
        let named = self.moved.values().map(|(_, at)| *at + NAMED_FOR);
        if let Some(until) = named.filter(|until| *until > now).min() {
            self.unname = cx.spawn(async move |this, cx| {
                let wait = until.saturating_duration_since(now);
                cx.background_executor().timer(wait).await;
                this.update(cx, Self::show).ok();
            });
        }
        self.shown = cursors;
    }
}

impl Cursor {
    fn decorations(&self) -> impl Iterator<Item = Decoration> + use<> {
        let Selection { anchor, head } = self.selection;
        let color = hsla(self.person.color);
        let marked = (anchor != head).then(|| {
            let mut style = MarkStyle {
                corner_radius: px(2.),
                ..MarkStyle::default()
            };
            style.text.background_color = Some(color.opacity(0.25));
            Decoration::mark(anchor.min(head)..anchor.max(head), style)
        });
        let caret = Decoration::inline(head, 1, self.caret(color));
        marked.into_iter().chain([caret])
    }

    fn caret(&self, color: Hsla) -> Widget {
        let peer = &self.person.peer;
        let name = SharedString::from(peer.display_name.clone());
        let is_named = self.is_named;
        let key = format!("{}-{is_named}", peer.client_id);
        Widget::new(SharedString::from(key), move |context, window, _| {
            let height = context.text_style.line_height_in_pixels(window.rem_size());
            let label = div()
                .absolute()
                .left_0()
                .bottom(height)
                .px(px(4.))
                .rounded(px(3.))
                .bg(color)
                .text_color(white())
                .text_size(px(10.))
                .line_height(px(14.))
                .whitespace_nowrap()
                .child(name.clone());
            div()
                .debug_selector(|| "other-cursor".to_owned())
                .relative()
                .w(px(0.))
                .h(height)
                .child(
                    div()
                        .absolute()
                        .left(px(-1.))
                        .top_0()
                        .w(px(2.))
                        .h(height)
                        .bg(color),
                )
                .children(is_named.then_some(label))
                .into_any_element()
        })
        .estimated_size(size(px(0.), px(20.)))
    }
}
