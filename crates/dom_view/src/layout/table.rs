//! Tables with automatic and fixed columns, after CSS Tables 3 as far as browsers agree on it.
//! Borders that collapse are drawn over each other, which looks the same as long as neighbours
//! have the same border.

use rustc_hash::FxHashMap;
use taffy::{
    AvailableSpace, CompactLength, Layout, LayoutInput, LayoutOutput, Line, MaybeResolve,
    OofCandidates, Point, Rect, RequestedAxis, RunMode, Size, SizingMode,
};

use super::{Pass, cell_offset, insets, positioning_area};
use crate::{
    boxes::BoxId,
    style::{Display, LayoutStyle, resolve_calc},
};

/// What a table asks of a cell. Callers replace what differs.
pub(super) const INPUT: LayoutInput = LayoutInput {
    run_mode: RunMode::ComputeSize,
    sizing_mode: SizingMode::InherentSize,
    axis: RequestedAxis::Both,
    known_dimensions: Size::NONE,
    known_dimensions_are_definite: Size {
        width: true,
        height: true,
    },
    parent_size: Size::NONE,
    available_space: Size {
        width: AvailableSpace::MaxContent,
        height: AvailableSpace::MaxContent,
    },
    vertical_margins_are_collapsible: Line::FALSE,
};

struct Cell {
    id: BoxId,
    row: usize,
    column: usize,
    rows: usize,
    columns: usize,
}

struct Row {
    id: BoxId,
    /// The group that it is in.
    group: Option<BoxId>,
}

#[derive(Default)]
struct Grid {
    rows: Vec<Row>,
    cells: Vec<Cell>,
    columns: usize,
    captions: Vec<BoxId>,
    /// The widths that `<col>` elements ask for.
    column_boxes: Vec<BoxId>,
}

#[derive(Clone, Copy, Debug, Default)]
struct Column {
    min: f32,
    max: f32,
    percent: Option<f32>,
    is_fixed: bool,
}

/// The space between neighbours along one axis. It is negative where borders cover each other.
struct Spacing {
    edges: f32,
    between: Vec<f32>,
}

impl Spacing {
    fn total(&self) -> f32 {
        self.between.iter().sum::<f32>() + self.edges * 2.0
    }

    fn between(&self, range: std::ops::Range<usize>) -> f32 {
        self.between.get(range).unwrap_or_default().iter().sum()
    }

    /// Where each part starts, followed by the end of the last one.
    fn starts(&self, sizes: &[f32]) -> Vec<f32> {
        let mut position = self.edges;
        sizes
            .iter()
            .enumerate()
            .map(|(index, size)| {
                let start = position;
                position += size + self.between.get(index).copied().unwrap_or(0.0);
                start
            })
            .collect()
    }
}

pub(super) fn compute(pass: &mut Pass<'_, '_>, id: BoxId, inputs: LayoutInput) -> LayoutOutput {
    let style = pass.tree[id].style.clone();
    let grid = Grid::of(pass, id);
    let parent = inputs.parent_size;
    let (padding, border) = insets(&style.layout, parent.width);
    let padding = if style.collapses_borders {
        Rect::zero()
    } else {
        padding
    };
    let inset = padding + border;
    let (across, down) = grid.spacing(pass, id);
    let mut columns = grid.columns(pass, style.has_fixed_columns);

    let has_styles = inputs.sizing_mode == SizingMode::InherentSize;
    let resolve = |length: Option<f32>| length.filter(|_| has_styles);
    let own_width = resolve(
        style
            .layout
            .size
            .width
            .maybe_resolve(parent.width, resolve_calc),
    );
    let min_width = resolve(
        style
            .layout
            .min_size
            .width
            .maybe_resolve(parent.width, resolve_calc),
    );
    let max_width = resolve(
        style
            .layout
            .max_size
            .width
            .maybe_resolve(parent.width, resolve_calc),
    );
    let around = inset.horizontal_axis_sum() + across.total();
    let smallest: f32 = columns.iter().map(|column| column.min).sum::<f32>() + around;
    let widest: f32 = columns.iter().map(|column| column.max).sum::<f32>() + around;
    let known_width = inputs.known_dimensions.width.or(own_width);
    let width = known_width
        .unwrap_or(match inputs.available_space.width {
            AvailableSpace::Definite(width) => widest.min(width),
            AvailableSpace::MinContent => smallest,
            AvailableSpace::MaxContent => widest,
        })
        .min(max_width.unwrap_or(f32::INFINITY))
        .max(min_width.unwrap_or(0.0))
        .max(smallest);
    let is_fixed = style.has_fixed_columns && known_width.is_some();
    let widths = distribute(&mut columns, width - around, is_fixed);
    if inputs.run_mode == RunMode::ComputeSize && inputs.axis == RequestedAxis::Horizontal {
        return LayoutOutput::from_outer_size(Size { width, height: 0.0 });
    }

    let captions = grid.measure_captions(pass, width);
    let caption_height: f32 = captions.iter().map(|(_, size)| size.height).sum();
    let natural_heights = grid.cell_heights(pass, &widths, &across);
    let mut heights = grid.row_heights(pass, &natural_heights, &down);
    let own_height = resolve(
        style
            .layout
            .size
            .height
            .maybe_resolve(parent.height, resolve_calc),
    );
    let min_height = resolve(
        style
            .layout
            .min_size
            .height
            .maybe_resolve(parent.height, resolve_calc),
    );
    let natural =
        heights.iter().sum::<f32>() + down.total() + inset.vertical_axis_sum() + caption_height;
    let height = inputs
        .known_dimensions
        .height
        .or(own_height)
        .unwrap_or(natural)
        .max(min_height.unwrap_or(0.0))
        .max(natural);
    let extra = height - natural;
    if extra > 0.0 && !heights.is_empty() {
        let total: f32 = heights.iter().sum();
        let count = heights.len() as f32;
        for height in &mut heights {
            *height += if total > 0.0 {
                extra * *height / total
            } else {
                extra / count
            };
        }
    }
    let size = Size { width, height };
    let mut output = LayoutOutput::from_outer_size(size);
    if inputs.run_mode != RunMode::PerformLayout {
        return output;
    }

    let mut top = 0.0;
    let mut bottom = height;
    for (caption, size) in captions {
        let is_below = pass.tree[caption].style.is_caption_below;
        let y = if is_below {
            bottom -= size.height;
            bottom
        } else {
            top += size.height;
            top - size.height
        };
        let location = Point { x: 0.0, y };
        place(
            pass,
            caption,
            location,
            size,
            Some(width),
            &mut output.oof_candidates,
        );
    }
    let origin = Point {
        x: inset.left,
        y: inset.top + top,
    };
    let lefts = across.starts(&widths);
    let tops = down.starts(&heights);
    let inner_width: f32 = widths.iter().sum::<f32>() + across.between(0..widths.len());
    let row_size = |row: usize| Size {
        width: inner_width,
        height: heights[row],
    };
    let mut group_tops: FxHashMap<BoxId, (f32, f32)> = FxHashMap::default();
    for (index, row) in grid.rows.iter().enumerate() {
        let (top, bottom) = (tops[index], tops[index] + heights[index]);
        if let Some(group) = row.group {
            group_tops.entry(group).or_insert((top, bottom)).1 = bottom;
        }
    }
    for (group, (top, bottom)) in &group_tops {
        pass.tree.get_mut(*group).layout = Layout {
            location: Point {
                x: origin.x + across.edges,
                y: origin.y + top,
            },
            size: Size {
                width: inner_width,
                height: bottom - top,
            },
            ..Layout::new()
        };
    }
    for (index, row) in grid.rows.iter().enumerate() {
        let group = row.group.and_then(|group| group_tops.get(&group));
        let location = match group {
            Some((top, _)) => Point {
                x: 0.0,
                y: tops[index] - top,
            },
            None => Point {
                x: origin.x + across.edges,
                y: origin.y + tops[index],
            },
        };
        let (_, border) = insets(&pass.tree[row.id].style.layout, None);
        pass.tree.get_mut(row.id).layout = Layout {
            location,
            size: row_size(index),
            border,
            ..Layout::new()
        };
    }
    for (index, cell) in grid.cells.iter().enumerate() {
        let last_row = (cell.row + cell.rows).min(heights.len()) - 1;
        let size = Size {
            width: spanned(&widths, &across, cell.column, cell.columns),
            height: tops[last_row] + heights[last_row] - tops[cell.row],
        };
        let location = Point {
            x: lefts[cell.column] - across.edges,
            y: 0.0,
        };
        let offset = cell_offset(
            &pass.tree[cell.id].style,
            size.height - natural_heights[index],
        );
        let mut candidates = OofCandidates::NONE;
        place(
            pass,
            cell.id,
            location,
            size,
            Some(size.width),
            &mut candidates,
        );
        let layout_box = pass.tree.get_mut(cell.id);
        layout_box.content_offset = offset;
        candidates.translate(Point {
            x: origin.x + across.edges,
            y: origin.y + tops[cell.row],
        });
        output.oof_candidates.append(&mut candidates);
    }
    output.oof_positioning_area = Some(positioning_area(size, border));
    output
}

fn place(
    pass: &mut Pass<'_, '_>,
    id: BoxId,
    location: Point<f32>,
    size: Size<f32>,
    basis: Option<f32>,
    candidates: &mut OofCandidates,
) {
    let mut output = pass.compute(
        id.into(),
        LayoutInput {
            run_mode: RunMode::PerformLayout,
            known_dimensions: size.map(Some),
            parent_size: Size {
                width: basis,
                height: None,
            },
            available_space: size.map(AvailableSpace::Definite),
            ..INPUT
        },
        None,
    );
    let (padding, border) = insets(&pass.tree[id].style.layout, basis);
    pass.tree.get_mut(id).layout = Layout {
        location,
        size,
        padding,
        border,
        ..Layout::new()
    };
    output.oof_candidates.translate(location);
    candidates.append(&mut output.oof_candidates);
}

fn spanned(widths: &[f32], spacing: &Spacing, start: usize, count: usize) -> f32 {
    let end = (start + count).min(widths.len());
    widths[start..end].iter().sum::<f32>() + spacing.between(start..end.saturating_sub(1))
}

impl Grid {
    fn of(pass: &Pass<'_, '_>, table: BoxId) -> Self {
        let mut grid = Self::default();
        let tree = &*pass.tree;
        let mut groups: [Vec<Row>; 3] = Default::default();
        let mut has_header = false;
        let mut has_footer = false;
        for child in &tree[table].children {
            let part = &tree[*child];
            let mut order = 1;
            match part.display {
                Display::Caption => grid.captions.push(*child),
                Display::Column | Display::ColumnGroup => grid.column_boxes.push(*child),
                Display::Row => groups[1].push(Row {
                    id: *child,
                    group: None,
                }),
                display if display.is_row_group() => {
                    // Only the first header and the first footer are moved to the edge.
                    if display == Display::HeaderGroup && !has_header {
                        has_header = true;
                        order = 0;
                    } else if display == Display::FooterGroup && !has_footer {
                        has_footer = true;
                        order = 2;
                    }
                    groups[order].extend(part.children.iter().map(|row| Row {
                        id: *row,
                        group: Some(*child),
                    }));
                }
                _ => {}
            }
        }
        grid.rows = groups.into_iter().flatten().collect();
        let mut taken: Vec<usize> = Vec::new();
        for (row, entry) in grid.rows.iter().enumerate() {
            let mut column = 0;
            for id in &tree[entry.id].children {
                while taken.get(column).is_some_and(|until| *until > row) {
                    column += 1;
                }
                let (columns, rows) = tree[*id].span;
                let (columns, rows) = (usize::from(columns), usize::from(rows));
                let end = column + columns;
                if taken.len() < end {
                    taken.resize(end, 0);
                }
                taken[column..end].fill(row + rows);
                grid.cells.push(Cell {
                    id: *id,
                    row,
                    column,
                    rows,
                    columns,
                });
                column = end;
            }
        }
        grid.columns = taken.len();
        grid
    }

    fn spacing(&self, pass: &Pass<'_, '_>, table: BoxId) -> (Spacing, Spacing) {
        let style = &pass.tree[table].style;
        let (rows, columns) = (self.rows.len(), self.columns);
        let gaps = |count: usize| count.saturating_sub(1);
        if !style.collapses_borders {
            let (across, down) = style.border_spacing;
            let spacing = |space: f32, count: usize| Spacing {
                edges: if count == 0 { 0.0 } else { space },
                between: vec![space; gaps(count)],
            };
            return (spacing(across, columns), spacing(down, rows));
        }
        let mut lefts = vec![0.0_f32; columns];
        let mut rights = vec![0.0_f32; columns];
        let mut tops = vec![0.0_f32; rows];
        let mut bottoms = vec![0.0_f32; rows];
        for cell in &self.cells {
            let borders = &pass.tree[cell.id].style.decorations.borders;
            let last_column = cell.column + cell.columns - 1;
            let last_row = (cell.row + cell.rows - 1).min(rows - 1);
            let widen = |widest: &mut f32, width: f32| *widest = widest.max(width);
            widen(&mut lefts[cell.column], borders.left.width);
            widen(&mut rights[last_column], borders.right.width);
            widen(&mut tops[cell.row], borders.top.width);
            widen(&mut bottoms[last_row], borders.bottom.width);
        }
        let overlaps = |ends: &[f32], starts: &[f32]| Spacing {
            edges: 0.0,
            between: ends
                .iter()
                .zip(starts.iter().skip(1))
                .map(|(end, start)| -end.min(*start))
                .collect(),
        };
        (overlaps(&rights, &lefts), overlaps(&bottoms, &tops))
    }

    fn columns(&self, pass: &mut Pass<'_, '_>, has_fixed_columns: bool) -> Vec<Column> {
        let mut columns = vec![Column::default(); self.columns];
        let mut index = 0;
        for id in &self.column_boxes {
            let layout_box = &pass.tree[*id];
            let wish = Column::wish(&layout_box.style.layout);
            for _ in 0..layout_box.span.0 {
                if let (Some(column), Some(wish)) = (columns.get_mut(index), wish) {
                    *column = wish;
                }
                index += 1;
            }
        }
        let mut wide = Vec::new();
        for (index, cell) in self.cells.iter().enumerate() {
            if has_fixed_columns && cell.row > 0 {
                continue;
            }
            let style = pass.tree[cell.id].style.clone();
            let wish = Column::wish(&style.layout);
            let mut width = |available: AvailableSpace| {
                let inputs = LayoutInput {
                    axis: RequestedAxis::Horizontal,
                    available_space: Size {
                        width: available,
                        height: AvailableSpace::MaxContent,
                    },
                    ..INPUT
                };
                pass.compute(cell.id.into(), inputs, None).size.width
            };
            let min = width(AvailableSpace::MinContent);
            let max = width(AvailableSpace::MaxContent).max(min);
            if cell.columns > 1 {
                wide.push((index, min, max));
                continue;
            }
            let column = &mut columns[cell.column];
            column.min = column.min.max(min);
            column.max = column.max.max(max);
            if let Some(wish) = wish {
                column.is_fixed |= wish.is_fixed;
                column.percent = match (column.percent, wish.percent) {
                    (Some(one), Some(other)) => Some(one.max(other)),
                    (one, other) => one.or(other),
                };
            }
        }
        for (index, min, max) in wide {
            let cell = &self.cells[index];
            let spanned = &mut columns[cell.column..cell.column + cell.columns];
            let count = spanned.len() as f32;
            let total: f32 = spanned.iter().map(|column| column.max).sum();
            let missing_min = min - spanned.iter().map(|column| column.min).sum::<f32>();
            let missing_max = max - total;
            for column in spanned {
                let share = if total > 0.0 {
                    column.max / total
                } else {
                    1.0 / count
                };
                column.min += missing_min.max(0.0) * share;
                column.max = (column.max + missing_max.max(0.0) * share).max(column.min);
            }
        }
        columns
    }

    fn measure_captions(&self, pass: &mut Pass<'_, '_>, width: f32) -> Vec<(BoxId, Size<f32>)> {
        self.captions
            .iter()
            .map(|id| {
                let inputs = LayoutInput {
                    known_dimensions: Size {
                        width: Some(width),
                        height: None,
                    },
                    ..INPUT
                };
                (*id, pass.compute((*id).into(), inputs, None).size)
            })
            .collect()
    }

    fn cell_heights(&self, pass: &mut Pass<'_, '_>, widths: &[f32], spacing: &Spacing) -> Vec<f32> {
        self.cells
            .iter()
            .map(|cell| {
                let width = spanned(widths, spacing, cell.column, cell.columns);
                let inputs = LayoutInput {
                    known_dimensions: Size {
                        width: Some(width),
                        height: None,
                    },
                    parent_size: Size {
                        width: Some(width),
                        height: None,
                    },
                    available_space: Size {
                        width: AvailableSpace::Definite(width),
                        height: AvailableSpace::MaxContent,
                    },
                    ..INPUT
                };
                pass.compute(cell.id.into(), inputs, None).size.height
            })
            .collect()
    }

    fn row_heights(
        &self,
        pass: &Pass<'_, '_>,
        cell_heights: &[f32],
        spacing: &Spacing,
    ) -> Vec<f32> {
        let mut heights: Vec<f32> = self
            .rows
            .iter()
            .map(|row| {
                let height = pass.tree[row.id].style.layout.size.height;
                height.maybe_resolve(None, resolve_calc).unwrap_or(0.0)
            })
            .collect();
        for (cell, height) in self.cells.iter().zip(cell_heights) {
            if cell.rows == 1 {
                heights[cell.row] = heights[cell.row].max(*height);
            }
        }
        for (cell, height) in self.cells.iter().zip(cell_heights) {
            if cell.rows > 1 {
                let end = (cell.row + cell.rows).min(heights.len());
                let current: f32 =
                    heights[cell.row..end].iter().sum::<f32>() + spacing.between(cell.row..end - 1);
                heights[end - 1] += (height - current).max(0.0);
            }
        }
        heights
    }
}

impl Column {
    /// The width that a cell or a `<col>` asks for.
    fn wish(style: &LayoutStyle) -> Option<Self> {
        let width = style.size.width;
        if width.tag() == CompactLength::PERCENT_TAG {
            return Some(Self {
                percent: Some(width.value()),
                ..Self::default()
            });
        }
        let width = width.maybe_resolve(None, resolve_calc)?;
        Some(Self {
            min: 0.0,
            max: width,
            percent: None,
            is_fixed: true,
        })
    }
}

/// Shares the width of a table out among its columns.
fn distribute(columns: &mut [Column], available: f32, is_fixed: bool) -> Vec<f32> {
    if is_fixed {
        let mut widths: Vec<Option<f32>> = columns
            .iter()
            .map(|column| match column.percent {
                Some(percent) => Some(percent * available),
                None => column.is_fixed.then_some(column.max),
            })
            .collect();
        let taken: f32 = widths.iter().flatten().sum();
        let open = widths.iter().filter(|width| width.is_none()).count();
        let rest = (available - taken).max(0.0);
        if open == 0 && taken > 0.0 {
            return widths
                .iter()
                .map(|width| width.unwrap_or(0.0) * (1.0 + rest / taken))
                .collect();
        }
        for width in &mut widths {
            width.get_or_insert(rest / open.max(1) as f32);
        }
        return widths.into_iter().flatten().collect();
    }
    for column in columns.iter_mut() {
        if let Some(percent) = column.percent {
            column.max = (percent * available).max(column.min);
        }
    }
    let sum = |value: fn(&Column) -> f32| columns.iter().map(value).sum::<f32>();
    let (min, max) = (sum(|column| column.min), sum(|column| column.max));
    if available <= min {
        return columns.iter().map(|column| column.min).collect();
    }
    if available < max {
        // Columns with a percentage or a length come before those that take what is there.
        let has_wish = |column: &Column| column.percent.is_some() || column.is_fixed;
        let wishes: f32 = columns
            .iter()
            .map(|column| {
                if has_wish(column) {
                    column.max
                } else {
                    column.min
                }
            })
            .sum();
        let (first, share) = if wishes <= available {
            let open: f32 = columns
                .iter()
                .filter(|column| !has_wish(column))
                .map(|column| column.max - column.min)
                .sum();
            (true, (available - wishes) / open.max(f32::EPSILON))
        } else {
            (false, (available - min) / (wishes - min))
        };
        return columns
            .iter()
            .map(|column| match (has_wish(column), first) {
                (true, true) => column.max,
                (true, false) | (false, true) => column.min + (column.max - column.min) * share,
                (false, false) => column.min,
            })
            .collect();
    }
    let extra = available - max;
    let groups: [fn(&Column) -> bool; 3] = [
        |column| column.percent.is_none() && !column.is_fixed,
        |column| column.percent.is_none(),
        |_| true,
    ];
    let Some(takes_more) = groups.into_iter().find(|group| columns.iter().any(group)) else {
        return Vec::new();
    };
    let count = columns.iter().filter(|column| takes_more(column)).count();
    let total: f32 = columns
        .iter()
        .filter(|column| takes_more(column))
        .map(|column| column.max)
        .sum();
    columns
        .iter()
        .map(|column| {
            if !takes_more(column) {
                return column.max;
            }
            let share = if total > 0.0 {
                column.max / total
            } else {
                1.0 / count as f32
            };
            column.max + extra * share
        })
        .collect()
}
