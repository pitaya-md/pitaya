use gpui::{
    AppContext, Bounds, Context, Div, FontWeight, InteractiveElement, IntoElement, ListAlignment,
    ListOffset, ListState, ParentElement, Pixels, SharedString, StatefulInteractiveElement, Styled,
    WeakEntity, div, px,
};
use properties::{
    Value,
    database::{GroupKey, RowId},
    is_empty,
};
use property_ui::{ValueRoom, value_view};
use ui::{Card, ContextMenu, Menu, ThemeContext, rems_from_px};
use vault::VaultPath;
use workspace::NoteSpot;

use crate::{
    lifted_card::HeldCard, open_database::Ready, page::DatabasePage, row_drag::DraggedRow,
    table::row_menu,
};

/// How far below the last card that shows the next ones are ready.
const OVERDRAW: f32 = 400.;

/// The cards of a list that scrolls by itself.
pub(crate) struct CardList {
    pub cards: Vec<RowId>,
    pub list: ListState,
}

/// Which values a card shows.
#[derive(Clone, Copy)]
pub(crate) struct CardValues<'a> {
    /// A property that the place of the card shows already.
    pub hidden: Option<&'a str>,
    pub most: usize,
}

impl CardList {
    pub fn new() -> Self {
        Self {
            cards: Vec::new(),
            list: ListState::new(0, ListAlignment::Top, px(OVERDRAW)),
        }
    }

    /// Takes these cards and leaves the ones that stay where they are on the screen. A list at its
    /// start stays there.
    pub fn follow(&mut self, cards: &[RowId]) {
        let is_same = |(before, now): &(&RowId, &RowId)| before == now;
        let start = self.cards.iter().zip(cards).take_while(is_same).count();
        let (before, now) = (&self.cards[start..], &cards[start..]);
        let ends = before.iter().rev().zip(now.iter().rev());
        let end = ends.take_while(is_same).count();
        let changed = start..self.cards.len() - end;
        if !changed.is_empty() || now.len() > end {
            // The list itself keeps the first card that shows, and would go down with it.
            let top = self.list.logical_scroll_top();
            let is_at_top = top.item_ix == 0 && top.offset_in_item == px(0.);
            self.list.splice(changed, now.len() - end);
            if is_at_top {
                self.list.scroll_to(top);
            }
        }
        cards.clone_into(&mut self.cards);
    }

    /// How much of a room the cards fill, after the list was laid out in it.
    pub fn height_in(&self, room: Bounds<Pixels>) -> Pixels {
        let Some(last) = self.cards.len().checked_sub(1) else {
            return px(0.);
        };
        match self.list.bounds_for_item(last) {
            Some(last) => (last.bottom() - room.top()).clamp(px(0.), room.size.height),
            None => room.size.height,
        }
    }

    pub fn show(&self, line: usize) {
        if self.list.bounds_for_item(line).is_some() {
            self.list.scroll_to_reveal_item(line);
        } else {
            self.list.scroll_to(ListOffset {
                item_ix: line,
                offset_in_item: px(0.),
            });
        }
    }

    /// The line itself, or the first one on the screen when this one is not there.
    pub fn in_sight(&self, line: usize) -> usize {
        let is_out = self.list.item_is_above_viewport(line) == Some(true)
            || self.list.item_is_below_viewport(line) == Some(true);
        match is_out {
            true => self.list.logical_scroll_top().item_ix,
            false => line,
        }
    }
}

impl DatabasePage {
    /// Whether the note shows beside the view.
    pub(crate) fn is_peeked(&self, path: &VaultPath) -> bool {
        self.peek.as_ref().is_some_and(|peek| peek.row == *path)
    }

    /// A place for one note outside of a table. It has the menu and the commands of the row, and
    /// with `dragged` the mouse can take it elsewhere.
    pub(crate) fn note_place(
        &self,
        id: SharedString,
        path: &VaultPath,
        dragged: Option<Option<GroupKey>>,
        face: impl IntoElement,
        more: impl Fn(Menu, &WeakEntity<Self>) -> Menu + 'static,
        cx: &Context<Self>,
    ) -> Div {
        let place = div()
            .id(SharedString::from(format!("{id}/place")))
            .w_full()
            .min_w_0()
            .child(NoteSpot::row(path.clone(), 0, face));
        let page = cx.weak_entity();
        let place = match dragged {
            None => place,
            Some(Some(group)) => {
                let row = DraggedRow::new(path, Some(group));
                place.on_drag(row, move |row, grip, window, cx| {
                    HeldCard::lift(&page, row, grip, window, cx)
                })
            }
            Some(None) => {
                let row = DraggedRow::new(path, None);
                place.on_drag(row, |row, _, _, cx| cx.new(|_| row.clone()))
            }
        };
        let (page, row) = (cx.weak_entity(), path.clone());
        let menu = ContextMenu::new(
            SharedString::from(format!("{id}/menu")),
            move |menu, _, _| more(row_menu(menu, &row, &page), &page),
        );
        let menu = menu.w_full().min_w_0().child(place);
        self.row_commands(div().w_full().min_w_0(), path, cx)
            .child(menu)
    }

    /// The title and the first values of a note, or the field for its name.
    pub(crate) fn note_card(
        &self,
        id: SharedString,
        path: &VaultPath,
        values: CardValues<'_>,
        ready: &Ready,
        cx: &Context<Self>,
    ) -> Card {
        let title = SharedString::from(live_index::title(path).to_owned());
        let card = Card::new(id, title.clone()).selected(self.is_peeked(path));
        if let Some(field) = self.name_field(path) {
            return card.child(div().p(rems_from_px(8.)).child(field));
        }
        let values = self.card_values(path, values, ready, cx);
        let face = div()
            .flex()
            .flex_col()
            .gap(rems_from_px(8.))
            .p(rems_from_px(12.))
            .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
            .children(values);
        let opened = path.clone();
        card.child(face)
            .on_click(cx.listener(move |this, click, window, cx| {
                this.click_row(&opened, click, window, cx);
            }))
    }

    pub(crate) fn card_values(
        &self,
        path: &VaultPath,
        CardValues { hidden, most }: CardValues<'_>,
        ready: &Ready,
        cx: &Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let context = self.rows.read(cx).context();
        let shown = ready.database.columns(ready.view()).into_iter();
        let shown = shown.filter(|property| Some(property.key()) != hidden);
        let values = shown.take(most).filter_map(|property| {
            let value = ready.value(path.as_str(), property)?;
            let is_shown = !is_empty(&value) && value != Value::Bool(false);
            is_shown.then(|| {
                let value = value_view(property, Some(&value), ValueRoom::Line, context, cx);
                div().min_w_0().max_w_full().child(value)
            })
        });
        let values: Vec<_> = values.collect();
        let place = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(rems_from_px(8.))
            .text_size(rems_from_px(12.))
            .text_color(cx.theme().colors.text_secondary);
        (!values.is_empty()).then(|| place.children(values))
    }
}
