use gpui::{Pixels, px};
use std::{cmp::Ordering, ops::Range, sync::Arc};
use sum_tree::{ContextLessSummary, Dimension, Dimensions, Item, SumTree};

/// The height of every buffer row: exact for rows that were laid out, estimated for the rest. Rows
/// drawn as part of an earlier line have no height.
#[derive(Clone)]
pub(crate) struct HeightMap {
    rows: SumTree<RowHeight>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct RowHeight {
    height: Pixels,
    /// How wide the text of each cell is when it does not wrap, for a row of a table that was
    /// measured.
    pub cells: Option<Arc<[Pixels]>>,
}

impl From<Pixels> for RowHeight {
    fn from(height: Pixels) -> Self {
        Self {
            height,
            cells: None,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Summary {
    rows: usize,
    height: f64,
}

impl Item for RowHeight {
    type Summary = Summary;

    fn summary(&self, (): ()) -> Summary {
        Summary {
            rows: 1,
            height: f64::from(f32::from(self.height)),
        }
    }
}

impl ContextLessSummary for Summary {
    fn zero() -> Self {
        Self {
            rows: 0,
            height: 0.,
        }
    }

    fn add_summary(&mut self, other: &Self) {
        self.rows += other.rows;
        self.height += other.height;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Rows(usize);

impl Dimension<'_, Summary> for Rows {
    fn zero((): ()) -> Self {
        Self(0)
    }

    fn add_summary(&mut self, summary: &Summary, (): ()) {
        self.0 += summary.rows;
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Height(f64);

impl PartialOrd for Height {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Eq for Height {}

impl Ord for Height {
    fn cmp(&self, other: &Self) -> Ordering {
        self.0.total_cmp(&other.0)
    }
}

impl Dimension<'_, Summary> for Height {
    fn zero((): ()) -> Self {
        Self(0.)
    }

    fn add_summary(&mut self, summary: &Summary, (): ()) {
        self.0 += summary.height;
    }
}

impl HeightMap {
    pub fn new(heights: impl IntoIterator<Item = Pixels>) -> Self {
        Self {
            rows: SumTree::from_iter(heights.into_iter().map(RowHeight::from), ()),
        }
    }

    pub fn splice<T: Into<RowHeight>>(
        &mut self,
        rows: Range<usize>,
        heights: impl IntoIterator<Item = T>,
    ) {
        let mut cursor = self.rows.cursor::<Rows>(());
        let mut spliced = cursor.slice(&Rows(rows.start), sum_tree::Bias::Right);
        spliced.extend(heights.into_iter().map(Into::into), ());
        cursor.seek_forward(&Rows(rows.end), sum_tree::Bias::Right);
        spliced.append(cursor.suffix(), ());
        drop(cursor);
        self.rows = spliced;
    }

    pub fn height(&self, row: usize) -> Option<Pixels> {
        self.row(row).map(|row| row.height)
    }

    pub fn row(&self, row: usize) -> Option<&RowHeight> {
        let (_, _, item) = self
            .rows
            .find::<Rows, _>((), &Rows(row), sum_tree::Bias::Right);
        item
    }

    pub fn set_cells(&mut self, row: usize, cells: Arc<[Pixels]>) {
        if let Some(height) = self.height(row) {
            let cells = Some(cells);
            self.splice(row..row + 1, [RowHeight { height, cells }]);
        }
    }

    pub fn row_count(&self) -> usize {
        self.rows.summary().rows
    }

    pub fn total(&self) -> Pixels {
        px(self.rows.summary().height as f32)
    }

    /// The distance from the top of the first row to the top of `row`.
    pub fn top(&self, row: usize) -> Pixels {
        let (start, _, _) =
            self.rows
                .find::<Dimensions<Rows, Height>, _>((), &Rows(row), sum_tree::Bias::Right);
        px(start.1.0 as f32)
    }

    /// The row at a distance from the top, and the distance from the top of that row.
    pub fn row_at(&self, y: Pixels) -> (usize, Pixels) {
        let y = f64::from(f32::from(y)).max(0.);
        let (start, _, item) =
            self.rows
                .find::<Dimensions<Height, Rows>, _>((), &Height(y), sum_tree::Bias::Right);
        match item {
            Some(_) => (start.1.0, px((y - start.0.0) as f32)),
            None => (self.row_count().saturating_sub(1), Pixels::ZERO),
        }
    }
}
