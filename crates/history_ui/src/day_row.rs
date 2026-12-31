use gpui::{AnyElement, App, IntoElement, SharedString, Window};
use row_list::{Row, RowPlace, RowTitle};

/// A row of a list that days divide.
#[derive(Clone, PartialEq)]
pub enum DayRow<K> {
    Day(SharedString),
    Item {
        key: K,
        name: SharedString,
        detail: SharedString,
    },
}

impl<K: Clone + PartialEq + 'static> Row for DayRow<K> {
    type Key = K;

    fn key(&self) -> Option<K> {
        match self {
            Self::Day(_) => None,
            Self::Item { key, .. } => Some(key.clone()),
        }
    }

    fn view(&self, place: RowPlace<Self>, _: &mut Window, _: &mut App) -> AnyElement {
        match self {
            Self::Day(day) => RowTitle::new(day.clone()).into_any_element(),
            Self::Item { name, detail, .. } => {
                let row = place.list_row(name.clone());
                row.detail(detail.clone(), Vec::new()).into_any_element()
            }
        }
    }
}
