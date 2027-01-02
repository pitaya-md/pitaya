use std::borrow::Cow;

use gpui::{
    AnyElement, App, Context, Entity, Focusable, InteractiveElement, IntoElement, ParentElement,
    SharedString, Styled, Subscription, Task, Window, div, relative,
};
use language::{Text, tr};
use properties::{
    NOTE_ICON,
    database::{RowId, ViewKind},
};
use properties_panel::PropertiesCard;
use ui::{
    Button, ButtonVariant, ControlSize, IconName, Label, LabelSize, Spinner, ThemeContext, Tone,
    rems_from_px,
};
use vault::VaultPath;
use workspace::{Flushed, Item, ItemEvent, NoteView};

use crate::{ClosePeek, open_database::Ready, page::DatabasePage};

const WIDTH: f32 = 440.;
/// In line with the text of the note.
const PADDING: f32 = 40.;

/// The note of one row, beside the view.
pub(crate) struct Peek {
    pub row: VaultPath,
    note: PeekNote,
}

enum PeekNote {
    Loading {
        _open: Task<()>,
    },
    Shown {
        note: Entity<NoteView>,
        _events: Subscription,
    },
    Failed(SharedString),
}

impl DatabasePage {
    /// The note beside the view, once it is loaded.
    pub fn peeked_note(&self) -> Option<&Entity<NoteView>> {
        match &self.peek.as_ref()?.note {
            PeekNote::Shown { note, .. } => Some(note),
            PeekNote::Loading { .. } | PeekNote::Failed(_) => None,
        }
    }

    /// Shows the note of a row beside the view. The focus stays on the row, and goes to the note
    /// when that shows already.
    pub(crate) fn peek(&mut self, row: VaultPath, window: &mut Window, cx: &mut Context<Self>) {
        if self.peek.as_ref().is_some_and(|peek| peek.row == row) {
            if let Some(note) = self.peeked_note() {
                window.focus(&note.focus_handle(cx), cx);
            }
            return;
        }
        self.leave_peek(window, cx);
        let (workspace, path) = (self.workspace.clone(), row.clone());
        let open = cx.spawn_in(window, async move |this, cx| {
            let opened = workspace.update_in(cx, |workspace, window, cx| {
                workspace.note_view(path, window, cx)
            });
            let opened = match opened {
                Ok(opened) => opened.await,
                Err(error) => Err(error),
            };
            this.update_in(cx, |this, window, cx| {
                this.show_in_peek(opened, window, cx);
            })
            .ok();
        });
        self.peek = Some(Peek {
            row,
            note: PeekNote::Loading { _open: open },
        });
        cx.emit(ItemEvent::Changed);
        cx.notify();
    }

    fn show_in_peek(
        &mut self,
        opened: anyhow::Result<Entity<NoteView>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let note = match opened {
            Ok(note) => {
                let events = cx.subscribe_in(&note, window, |_, _, event, _, cx| {
                    if *event == ItemEvent::Changed {
                        cx.emit(ItemEvent::Changed);
                    }
                });
                PeekNote::Shown {
                    note,
                    _events: events,
                }
            }
            Err(error) => PeekNote::Failed(error.to_string().into()),
        };
        if let Some(peek) = &mut self.peek {
            peek.note = note;
        }
        self.show_properties_in_peek(cx);
        cx.emit(ItemEvent::Changed);
        cx.notify();
    }

    /// Lets the note show each property of the database that a person can fill in, as the view
    /// does, also those without a value.
    pub(crate) fn show_properties_in_peek(&self, cx: &mut Context<Self>) {
        let (Some(note), Some(ready)) = (self.peeked_note().cloned(), self.ready(cx)) else {
            return;
        };
        let database = &ready.database;
        let properties = database.properties().iter();
        let properties = properties
            .filter(|property| !database.is_read_only(property.key()))
            .filter(|property| property.definition().is_some() || property.key() != NOTE_ICON)
            .cloned()
            .collect();
        let vault = self.rows.read(cx).vault().clone();
        if let Some(card) = PropertiesCard::of(&note, &vault, cx) {
            card.update(cx, |card, cx| card.set_expected(properties, cx));
        }
    }

    /// Saves the note that showed. One that cannot be saved opens in a tab, which says why.
    fn leave_peek(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(Peek {
            row,
            note: PeekNote::Shown { note, .. },
        }) = self.peek.take()
        else {
            return;
        };
        if !note.read(cx).is_unsaved(cx) {
            return;
        }
        let saved = note.update(cx, |note, cx| note.flush(cx));
        cx.spawn_in(window, async move |this, cx| {
            let is_saved = saved.await == Flushed::Saved;
            this.update_in(cx, |this, window, cx| {
                if !is_saved {
                    this.open_row(row, window, cx);
                }
            })
            .ok();
            drop(note);
        })
        .detach();
    }

    pub(crate) fn close_peek(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = self.peek.as_ref().map(|peek| peek.row.clone()) else {
            return;
        };
        let had_focus = self.has_focus(window, cx);
        self.leave_peek(window, cx);
        if had_focus {
            self.focus_row(&row, window, cx);
        }
        cx.emit(ItemEvent::Changed);
        cx.notify();
    }

    /// Goes from the note back to its row, and from there closes the peek.
    pub(crate) fn step_out_of_peek(
        &mut self,
        _: &ClosePeek,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.return_card(window, cx) {
            return;
        }
        let Some(row) = self.peek.as_ref().map(|peek| peek.row.clone()) else {
            return cx.propagate();
        };
        let note = self.peeked_note();
        let is_in_note =
            note.is_some_and(|note| note.focus_handle(cx).contains_focused(window, cx));
        match is_in_note {
            true => self.focus_row(&row, window, cx),
            false => self.close_peek(window, cx),
        }
    }

    /// Closes the peek of a note that is gone.
    pub(crate) fn follow_peeked_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let files = self.rows.read(cx).vault().read(cx).files();
        if self
            .peek
            .as_ref()
            .is_some_and(|peek| !files.contains(&peek.row))
        {
            self.close_peek(window, cx);
        }
    }

    fn rows_as_shown<'a>(&self, ready: &'a Ready, cx: &App) -> Cow<'a, [RowId]> {
        match self.view_kind(cx) {
            Some(ViewKind::Table | ViewKind::Board) => ready.evaluation.rows_by_group().into(),
            _ => ready.evaluation.rows().into(),
        }
    }

    fn peek_at(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let row = self.ready(cx).and_then(|ready| {
            let row = *self.rows_as_shown(ready, cx).get(index)?;
            ready.path(row)
        });
        if let Some(row) = row {
            self.show_row(&row, cx);
            self.peek(row, window, cx);
        }
    }

    pub(crate) fn peek_view(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let peek = self.peek.as_ref()?;
        let note = match &peek.note {
            PeekNote::Loading { .. } => div()
                .p(rems_from_px(PADDING))
                .child(Spinner::new("opening", tr!("Opening the note")))
                .into_any_element(),
            PeekNote::Shown { note, .. } => note.clone().into_any_element(),
            PeekNote::Failed(error) => {
                let text = Label::new(tr!("The note cannot be shown: {error}"));
                let text = text.tone(Tone::Error);
                div()
                    .p(rems_from_px(PADDING))
                    .child(text)
                    .into_any_element()
            }
        };
        // A note that shows has its title above its text.
        let title = self.peeked_note().is_none().then(|| {
            let title = SharedString::from(live_index::title(&peek.row).to_owned());
            let title = Label::new(title).size(LabelSize::Large);
            div()
                .px(rems_from_px(PADDING))
                .child(div().truncate().child(title))
        });
        let peek = self
            .row_commands(div(), &peek.row, cx)
            .debug_selector(|| "peek".to_owned())
            .flex()
            .flex_col()
            .flex_none()
            .w(rems_from_px(WIDTH))
            .max_w(relative(0.5))
            .h_full()
            .border_l_1()
            .border_color(cx.theme().colors.border_subtle)
            .child(self.peek_bar(&peek.row, cx))
            .children(title)
            .child(div().flex_1().min_h_0().child(note));
        Some(peek.into_any_element())
    }

    fn peek_bar(&self, row: &VaultPath, cx: &Context<Self>) -> impl IntoElement + use<> {
        let place = self.ready(cx).and_then(|ready| {
            let row = ready.database.id(row.as_str())?;
            let rows = self.rows_as_shown(ready, cx);
            Some((rows.iter().position(|other| *other == row)?, rows.len()))
        });
        let button = |id: &'static str, icon, name: Text| {
            Button::icon_only(id, icon, name)
                .variant(ButtonVariant::Ghost)
                .size(ControlSize::Small)
        };
        let step = |id, icon, name, to: Option<usize>| {
            let go = cx.listener(move |this: &mut Self, _: &gpui::ClickEvent, window, cx| {
                if let Some(to) = to {
                    this.peek_at(to, window, cx);
                }
            });
            button(id, icon, name).disabled(to.is_none()).on_click(go)
        };
        let before = place.and_then(|(index, _)| index.checked_sub(1));
        let after = place.and_then(|(index, count)| Some(index + 1).filter(|next| *next < count));
        let position = place.map(|(index, count)| {
            let text = Label::new(tr!("{number} of {count}", number = index + 1));
            text.size(LabelSize::Small).tone(Tone::Muted)
        });
        let (in_tab, aside) = (row.clone(), row.clone());
        let open = button("peek-tab", IconName::ExternalLink, tr!("Open in Tab")).on_click(
            cx.listener(move |this, _, window, cx| {
                this.open_row(in_tab.clone(), window, cx);
            }),
        );
        let side = button("peek-side", IconName::Columns, tr!("Open to the Side")).on_click(
            cx.listener(move |this, _, window, cx| {
                this.open_row_aside(aside.clone(), window, cx);
            }),
        );
        let close = button("peek-close", IconName::Close, tr!("Close")).on_click(cx.listener(
            |this, _, window, cx| {
                this.close_peek(window, cx);
            },
        ));
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(rems_from_px(2.))
            .h(rems_from_px(44.))
            .px(rems_from_px(12.))
            .border_b_1()
            .border_color(cx.theme().colors.border_subtle)
            .child(step(
                "peek-before",
                IconName::ChevronUp,
                tr!("Previous Note"),
                before,
            ))
            .child(step(
                "peek-after",
                IconName::ChevronDown,
                tr!("Next Note"),
                after,
            ))
            .child(div().flex_1().px(rems_from_px(6.)).children(position))
            .child(open)
            .child(side)
            .child(close)
    }
}
