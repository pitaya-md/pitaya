use std::{collections::HashMap, ops::Range};

use editor::{Decoration, DecorationSet, Snapshot, Widget};
use gpui::{
    AnyElement, App, AppContext, Context, Empty, Entity, InteractiveElement, IntoElement,
    ParentElement, Styled, Subscription, Window, div, px, size,
};
use language::tr;
use ui::IconName;
use workspace::ShownNote;

use crate::{
    board::insert_drawing,
    source::{Content, Kind, Source, sources},
    view::{DiagramView, Home},
};

/// The pictures of one shown note.
pub struct Diagrams {
    note: ShownNote,
    diagrams: Vec<Diagram>,
    _subscription: Subscription,
}

struct Diagram {
    content: Content,
    range: Range<usize>,
    view: Entity<DiagramView>,
}

impl Diagrams {
    pub(crate) fn attach(note: ShownNote, _: &mut Window, cx: &mut App) -> Entity<Self> {
        let workspace = note.workspace.clone();
        note.writing.update(cx, |writing, _| {
            writing.add_insertion(tr!("Drawing"), IconName::Pencil, move |window, cx| {
                if let Some(workspace) = workspace.upgrade() {
                    workspace.update(cx, |workspace, cx| insert_drawing(workspace, window, cx));
                }
            });
        });
        cx.new(|cx| {
            let subscription = cx.observe(&note.preview, |this: &mut Self, _, cx| this.follow(cx));
            let mut this = Self {
                note,
                diagrams: Vec::new(),
                _subscription: subscription,
            };
            this.follow(cx);
            this
        })
    }

    /// The pictures that show now, in the order of the note.
    pub fn views(&self) -> impl Iterator<Item = &Entity<DiagramView>> {
        self.diagrams.iter().map(|diagram| &diagram.view)
    }

    /// The blocks in the text as it is now. `None` while the preview is behind it.
    fn sources(&self, cx: &App) -> Option<(Snapshot, Vec<Source>)> {
        let (document, text) = self.note.preview.read(cx).current_document(cx)?;
        let sources = sources(document, &text);
        Some((text, sources))
    }

    /// Blocks that stay the same keep their view. One that was edited keeps it too, so that the
    /// picture before stays until the next one is ready.
    fn follow(&mut self, cx: &mut Context<Self>) {
        let Some((text, sources)) = self.sources(cx) else {
            return;
        };
        if sources.is_empty() && self.diagrams.is_empty() {
            return;
        }
        let mut old = std::mem::take(&mut self.diagrams);
        let same: Vec<_> = sources
            .iter()
            .map(|source| {
                let same = old.iter().position(|old| old.content == source.content)?;
                Some(old.remove(same).view)
            })
            .collect();
        let mut edited = old.into_iter();
        let diagrams = sources.into_iter().zip(same).map(|(source, same)| {
            let Source { content, range, .. } = source;
            let view = same.unwrap_or_else(|| match edited.next() {
                Some(edited) => {
                    let content = content.clone();
                    edited
                        .view
                        .update(cx, |view, cx| view.set_content(content, cx));
                    edited.view
                }
                None => {
                    let home = Home {
                        document: self.note.document.clone(),
                        workspace: self.note.workspace.clone(),
                    };
                    cx.new(|cx| DiagramView::new(content.clone(), home, cx))
                }
            });
            Diagram {
                content,
                range,
                view,
            }
        });
        self.diagrams = diagrams.collect();
        let mut ids = HashMap::new();
        for diagram in &self.diagrams {
            let id = match diagram.content.kind {
                Kind::Drawing => drawing::id_of(&diagram.content.text).map(Some),
                Kind::Mermaid => Some(None),
            };
            if let Some(id) = id {
                let nth = ids.entry(id).or_insert(0);
                diagram.view.update(cx, |view, _| view.set_nth(*nth));
                *nth += 1;
            }
        }
        self.show(&text, cx);
    }

    fn show(&self, text: &Snapshot, cx: &mut Context<Self>) {
        let decorations = self.diagrams.iter().map(|diagram| {
            let range = diagram.range.clone();
            Decoration::replace_lines(range.clone(), widget(&diagram.view))
                .revealed_by(range)
                .alone()
        });
        match DecorationSet::new(text, decorations) {
            Ok(decorations) => {
                let editor = self.note.preview.read(cx).editor().clone();
                editor.update(cx, |editor, cx| {
                    editor.set_decorations(self.note.layer, decorations, cx);
                });
            }
            Err(error) => log::error!("the pictures of a note cannot show: {error}"),
        }
        cx.notify();
    }
}

/// The view holds the editor that shows the widget, so the widget holds the view weakly.
fn widget(view: &Entity<DiagramView>) -> Widget {
    let (view, told) = (view.downgrade(), view.downgrade());
    Widget::new(
        ("diagram", view.entity_id()),
        move |context, _, cx| -> AnyElement {
            let Some(view) = view.upgrade() else {
                return Empty.into_any_element();
            };
            let source =
                (!context.is_reading).then(|| (context.editor.clone(), context.range.start));
            view.update(cx, |view, _| view.place(context.available_width, source));
            div()
                .id(("diagram", view.entity_id()))
                .w(context.available_width)
                .block_mouse_except_scroll()
                .child(view)
                .into_any_element()
        },
    )
    .estimated_size(size(px(320.), px(320.)))
    .read_as(move |cx| {
        told.update(cx, |view, cx| view.read_aloud(cx))
            .unwrap_or_default()
    })
}
