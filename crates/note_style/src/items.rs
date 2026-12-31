use css::Longhand;
use theme::{Hook, TextStyle};

use crate::{
    boxes::{Fill, LineStyle, Sides},
    em,
    hooks::Hooks,
};

/// What stands before the text of a list item.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ItemMarker {
    Bullet,
    Number { digits: usize },
    Checkbox,
}

/// The line with the marker of a list item, and the lines after it.
#[derive(Clone, Debug, PartialEq)]
pub struct ItemStyle<T = LineStyle> {
    pub first: T,
    pub rest: T,
}

/// The items of one kind of list, by their marker and the item around them.
#[derive(Clone, Debug, PartialEq)]
pub struct ItemStyles<T = LineStyle>([[ItemStyle<T>; 3]; ItemMarker::ALL.len()]);

impl ItemMarker {
    /// Longer numbers move their text.
    const MOST_DIGITS: usize = 4;
    const ALL: [Self; 6] = [
        Self::Checkbox,
        Self::Bullet,
        Self::Number { digits: 1 },
        Self::Number { digits: 2 },
        Self::Number { digits: 3 },
        Self::Number { digits: 4 },
    ];

    fn index(self) -> usize {
        match self {
            Self::Checkbox => 0,
            Self::Bullet => 1,
            Self::Number { digits } => 1 + digits.clamp(1, Self::MOST_DIGITS),
        }
    }

    /// From the start of the marker to the text, in multiples of the font size.
    fn room(self) -> f32 {
        match self {
            Self::Checkbox => em::CHECKBOX_ROOM,
            Self::Bullet => em::BULLET_ROOM,
            Self::Number { digits } => digits as f32 * em::DIGIT + em::NUMBER_END,
        }
    }
}

impl<T> ItemStyles<T> {
    pub fn get(&self, marker: ItemMarker, outer: Option<ItemMarker>) -> &ItemStyle<T> {
        let place = match outer {
            None => 0,
            Some(ItemMarker::Bullet | ItemMarker::Number { .. }) => 1,
            Some(ItemMarker::Checkbox) => 2,
        };
        &self.0[marker.index()][place]
    }

    pub fn map<U>(&self, convert: impl Fn(&T) -> U) -> ItemStyles<U> {
        let convert = |item: &ItemStyle<T>| ItemStyle {
            first: convert(&item.first),
            rest: convert(&item.rest),
        };
        ItemStyles(
            self.0
                .each_ref()
                .map(|places| places.each_ref().map(convert)),
        )
    }
}

/// Lines have no room for the boxes of lists, so only the text and the space above an item count.
pub(crate) fn styles(hooks: &Hooks, list: Hook, item: Hook, font_size: f32) -> ItemStyles {
    let text = hooks.text_within(item, Hook::ReadingViewContent);
    let background = text.background_color;
    let line = LineStyle {
        background: background
            .or_else(|| hooks.text(list).background_color)
            .map(Fill::Color),
        text: TextStyle::without_background(text),
        ..LineStyle::default()
    };
    let top = hooks
        .length(item, Longhand::PaddingTop)
        .or_else(|| hooks.length(item, Longhand::MarginTop))
        .or_else(|| {
            hooks
                .theme
                .is_builtin()
                .then_some(font_size * em::ITEM_SPACE)
        })
        .unwrap_or_default();
    ItemStyles(ItemMarker::ALL.map(|marker| {
        [0., em::NESTED_LIST_LEAD, em::TASK_LIST_LEAD].map(|lead| {
            let (lead, room) = (font_size * lead, font_size * marker.room());
            ItemStyle {
                first: LineStyle {
                    hanging_indent: room,
                    padding: Sides {
                        top,
                        ..Sides::leading(lead)
                    },
                    ..line.clone()
                },
                rest: LineStyle {
                    padding: Sides::leading(lead + room),
                    ..line.clone()
                },
            }
        })
    }))
}
