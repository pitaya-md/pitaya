use std::ops::Range;

use super::flow::Piece;

/// A table whose header shows again on each page.
pub(crate) struct Table {
    pub header: Range<usize>,
    pub rows: Range<usize>,
}

/// Where a piece is on its page.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Placed {
    pub piece: usize,
    pub top: f32,
    /// A header that was on an earlier page too.
    pub is_repeated: bool,
}

pub(crate) type Sheet = Vec<Placed>;

/// Rounding must not push the last line of a page away.
const TOLERANCE: f32 = 0.01;

/// Fills each page as far as it goes. A page ends before the last piece that may start a new one.
pub(crate) fn paginate(pieces: &[Piece], tables: &[Table], height: f32) -> Vec<Sheet> {
    let mut sheets = Vec::new();
    let mut sheet = Sheet::new();
    let (mut first, mut next, mut bottom) = (0, 0, 0.);
    while let Some(piece) = pieces.get(next) {
        let space = if sheet.is_empty() { 0. } else { piece.space };
        if next > first && bottom + space + piece.height > height + TOLERANCE {
            let mut start = next;
            while start > first && pieces[start - 1].stays_with_next {
                start -= 1;
            }
            // Everything on the page belongs together, so it has to break somewhere.
            if start == first {
                start = next;
            }
            sheet.retain(|placed| placed.is_repeated || placed.piece < start);
            sheets.push(std::mem::take(&mut sheet));
            (first, next, bottom) = (start, start, 0.);
            if let Some(table) = tables.iter().find(|table| table.rows.contains(&start)) {
                let headers = pieces[table.header.clone()].iter();
                let header_height: f32 = headers.map(|header| header.height).sum();
                if header_height + pieces[start].height <= height {
                    for header in table.header.clone() {
                        sheet.push(Placed {
                            piece: header,
                            top: bottom,
                            is_repeated: true,
                        });
                        bottom += pieces[header].height;
                    }
                }
            }
            continue;
        }
        sheet.push(Placed {
            piece: next,
            top: bottom + space,
            is_repeated: false,
        });
        bottom += space + piece.height;
        next += 1;
    }
    sheets.push(sheet);
    sheets
}
