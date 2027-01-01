use markdown::Alignment;

use crate::NoteSpan;

/// A table as it shows while the cursor is not in it.
#[derive(Clone, Debug, PartialEq, Eq, Hash, uniffi::Record)]
pub struct NoteTable {
    /// How long the first line of its source is, in UTF-16 units. The table stands in place of it.
    pub first_line: u32,
    pub columns: Vec<CellAlignment>,
    /// The first one is the header. A row has at most one cell for each column.
    pub rows: Vec<NoteTableRow>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, uniffi::Record)]
pub struct NoteTableRow {
    pub cells: Vec<NoteCell>,
}

/// The source of a cell, without the blanks around it. It looks as text of the note does.
#[derive(Clone, Debug, PartialEq, Eq, Hash, uniffi::Record)]
pub struct NoteCell {
    /// Counted from where the table starts, in UTF-16 units.
    pub start: u32,
    pub text: String,
    pub spans: Vec<NoteSpan>,
    /// The style of its line, for [`NoteLook::line_styles`].
    ///
    /// [`NoteLook::line_styles`]: crate::NoteLook::line_styles
    pub line: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum CellAlignment {
    Start,
    Center,
    End,
}

impl From<Alignment> for CellAlignment {
    fn from(alignment: Alignment) -> Self {
        match alignment {
            Alignment::None | Alignment::Left => Self::Start,
            Alignment::Center => Self::Center,
            Alignment::Right => Self::End,
        }
    }
}

/// How wide each column of a table is, where `wanted` is what its longest text takes in one row.
/// Wide columns give room to the others, but none goes below `least`, so a table can still be wider
/// than `room`.
#[uniffi::export]
pub fn table_columns(wanted: Vec<f32>, least: f32, room: f32) -> Vec<f32> {
    let mut narrow_first = wanted.clone();
    narrow_first.sort_by(f32::total_cmp);
    let mut left = room;
    let mut most = f32::INFINITY;
    for (index, width) in narrow_first.iter().enumerate() {
        let share = left / (wanted.len() - index) as f32;
        if *width > share {
            most = share.max(least);
            break;
        }
        left -= width;
    }
    wanted.into_iter().map(|width| width.min(most)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wide_columns_share_the_room_that_narrow_ones_leave() {
        assert_eq!(table_columns(vec![50., 90.], 80., 300.), [50., 90.]);
        assert_eq!(
            table_columns(vec![400., 50., 900.], 80., 300.),
            [125., 50., 125.]
        );
        assert_eq!(table_columns(vec![400.; 5], 80., 300.), [80.; 5]);
    }
}
