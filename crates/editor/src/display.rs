use crate::table_tools::ColumnSize;
use crate::{
    change::Bias,
    decoration::{DecorationKind, DecorationSet, LineStyle, Replacement},
    folding::FOLDS,
    line_layout::has_rtl,
    selection::Selections,
    snapshot::Snapshot,
    style::EditorStyle,
    widget::Widget,
};
use gpui::{ElementId, Pixels, Refineable, Size, TextStyle};
use rustc_hash::FxHashMap;
use smallvec::SmallVec;
use std::{borrow::Cow, ops::Range, sync::Arc};

/// Names a set of decorations that is replaced as a whole.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct LayerId(pub(crate) usize);

pub(crate) type WidgetId = (LayerId, ElementId);
pub(crate) type WidgetSizes = FxHashMap<WidgetId, Size<Pixels>>;

#[derive(Clone)]
pub(crate) struct Layer {
    pub id: LayerId,
    pub priority: i32,
    pub decorations: DecorationSet,
}

/// Everything that decides what a line looks like, except where it is on the screen. Cloning is
/// cheap, so layout can run without borrowing the editor.
#[derive(Clone)]
pub(crate) struct Display {
    pub text: Snapshot,
    /// Where the text that can be seen and edited starts. Always the start of a line.
    pub start: usize,
    /// Sorted by ascending priority.
    pub layers: SmallVec<[Layer; 4]>,
    /// The selections that reveal decorations. `None` while nothing does.
    pub revealing: Option<Selections>,
    /// Uncommitted input method text.
    pub compositions: SmallVec<[Range<usize>; 1]>,
    pub style: Arc<EditorStyle>,
    pub wrap_width: Pixels,
    pub column_sizes: Vec<ColumnSize>,
    pub is_single_line: bool,
    /// Whether decorations only change what the text looks like, and nothing else is drawn.
    pub is_source: bool,
    pub rem_size: Pixels,
}

/// A decoration that is in effect, with the layer it came from.
pub(crate) struct ActiveDecoration<'a> {
    pub range: Range<usize>,
    pub kind: &'a DecorationKind,
    pub layer: LayerId,
}

/// The buffer rows that are drawn as one line. There is more than one when a replacement covers
/// the line breaks between them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LineSpan {
    pub rows: Range<usize>,
    pub range: Range<usize>,
}

impl LineSpan {
    /// Whether a caret at `offset` is drawn in the line.
    pub fn contains(&self, offset: usize) -> bool {
        self.range.start <= offset && offset <= self.range.end
    }
}

/// Text that is not drawn as itself.
pub(crate) struct Replaced<'a> {
    pub range: Range<usize>,
    pub replacement: &'a Replacement,
    pub layer: LayerId,
}

impl Display {
    /// Whether text that is wider than `wrap_width` goes on in another row.
    pub fn wraps(&self) -> bool {
        self.style.wraps && !self.is_single_line
    }

    pub fn first_row(&self) -> usize {
        self.text.row_at(self.start)
    }

    pub fn active(&self, range: Range<usize>) -> impl Iterator<Item = ActiveDecoration<'_>> {
        let alone = self.alone(&range);
        let layers = self.layers.iter().enumerate();
        layers
            .flat_map(move |(index, layer)| {
                layer
                    .decorations
                    .active_for(range.clone(), self.revealing.as_ref())
                    .map(move |decoration| (index, layer.id, decoration))
            })
            .filter(|(_, layer, decoration)| {
                let is_text = || {
                    matches!(
                        decoration.kind(),
                        DecorationKind::Mark(_) | DecorationKind::Line(_)
                    )
                };
                !self.is_source || *layer == FOLDS || is_text()
            })
            .filter(move |(index, _, decoration)| {
                let start = decoration.range().start;
                !alone.iter().any(|(above, lines)| {
                    index < above && lines.start <= start && start <= lines.end
                })
            })
            .map(|(_, layer, decoration)| ActiveDecoration {
                range: decoration.range(),
                kind: decoration.kind(),
                layer,
            })
    }

    /// What a decoration does to its line: all of it, or only the look of the text.
    pub fn line_style<'a>(&self, style: &'a Arc<LineStyle>) -> Cow<'a, Arc<LineStyle>> {
        if self.is_source {
            Cow::Owned(Arc::new(LineStyle {
                text: style.text.clone(),
                ..LineStyle::default()
            }))
        } else {
            Cow::Borrowed(style)
        }
    }

    /// The ranges near `range` where a layer leaves out what the layers below it have.
    fn alone(&self, range: &Range<usize>) -> SmallVec<[(usize, Range<usize>); 1]> {
        if self.is_source {
            return SmallVec::new();
        }
        let layers = self.layers.iter().enumerate();
        layers
            .filter(|(_, layer)| layer.decorations.has_alone())
            .flat_map(|(index, layer)| {
                layer
                    .decorations
                    .active_for(range.clone(), self.revealing.as_ref())
                    .filter(|decoration| decoration.is_alone())
                    .map(move |decoration| (index, decoration.range()))
            })
            .collect()
    }

    fn replaced(&self, range: Range<usize>) -> impl Iterator<Item = Replaced<'_>> {
        self.active(range)
            .filter_map(|decoration| match decoration.kind {
                DecorationKind::Replace(replacement) => Some(Replaced {
                    range: decoration.range,
                    replacement,
                    layer: decoration.layer,
                }),
                _ => None,
            })
    }

    /// Whether `range` has text that a decoration hides and that could be revealed.
    pub fn hides(&self, range: &Range<usize>) -> bool {
        !self.is_source
            && self.layers.iter().any(|layer| {
                layer.decorations.touching(range.clone()).any(|hidden| {
                    let hidden_range = hidden.range();
                    matches!(hidden.kind(), DecorationKind::Replace(_))
                        && hidden.reveal_range().is_some()
                        && hidden_range.start < range.end
                        && range.start < hidden_range.end
                })
            })
    }

    /// The text of a range without what is hidden in it. Widgets count as the text they stand for,
    /// and tabs separate the cells of a table.
    pub fn visible_text(&self, range: Range<usize>) -> String {
        let mut visible = String::new();
        let mut offset = range.start;
        for replaced in self.replacements(range.clone()) {
            let is_hidden = matches!(
                replaced.replacement,
                Replacement::Hidden | Replacement::Indent | Replacement::Gap
            );
            if !is_hidden || replaced.range.end <= offset || replaced.range.start >= range.end {
                continue;
            }
            visible.push_str(&self.text.slice(offset..replaced.range.start.max(offset)));
            let line = self.text.line_range(self.text.row_at(replaced.range.start));
            let is_between_cells = matches!(replaced.replacement, Replacement::Gap)
                && line.start < replaced.range.start
                && replaced.range.end < line.end.min(range.end);
            if is_between_cells && offset <= replaced.range.start {
                visible.push('\t');
            }
            offset = replaced.range.end.min(range.end);
        }
        visible.push_str(&self.text.slice(offset..range.end));
        visible
    }

    /// The replacements that touch `range`, in order and without overlaps. As in CodeMirror, the
    /// one that starts first is shown whole, and what is left of the next one follows it. Of
    /// those that start together, the one in the layer with the highest priority comes first.
    pub fn replacements(&self, range: Range<usize>) -> Vec<Replaced<'_>> {
        let mut replacements = self.replaced(range.clone()).collect::<Vec<_>>();
        while let Some(first) = replacements.iter().map(|found| found.range.start).min() {
            let found = replacements.len();
            let covering = self.replaced(first..first);
            replacements.extend(
                covering.filter(|other| other.range.start < first && first < other.range.end),
            );
            if replacements.len() == found {
                break;
            }
        }
        let gaps = self.table_gaps(&range);
        replacements.retain(|found| {
            !gaps.iter().any(|(_, gap, line)| {
                line.start <= found.range.start
                    && found.range.end <= line.end
                    && found.range.start < gap.end
                    && gap.start < found.range.end
            })
        });
        let touched = gaps
            .into_iter()
            .filter(|(_, gap, _)| gap.start <= range.end && range.start <= gap.end);
        replacements.extend(touched.map(|(layer, range, _)| Replaced {
            range,
            replacement: &Replacement::Gap,
            layer,
        }));
        let rank = |id: LayerId| self.layers.iter().rev().position(|layer| layer.id == id);
        replacements.sort_by_key(|found| (found.range.start, rank(found.layer)));
        let mut shown_to = 0;
        replacements.retain_mut(|found| {
            found.range.start = found.range.start.max(shown_to);
            shown_to = shown_to.max(found.range.end);
            !found.range.is_empty()
        });
        replacements
    }

    /// The line that `row` is drawn in.
    pub fn line_at(&self, row: usize) -> LineSpan {
        let text = &self.text;
        let first_row = self.first_row();
        let mut first = row.max(first_row);
        while first > first_row {
            let previous_end = text.line_range(first - 1).end;
            let start = text.line_start(first);
            let covering = self
                .replaced(previous_end..start)
                .filter(|replaced| {
                    replaced.range.start <= previous_end && replaced.range.end >= start
                })
                .map(|replaced| replaced.range.start)
                .min();
            match covering {
                Some(start) => first = text.row_at(start),
                None => break,
            }
        }
        let mut last = first.max(row);
        while last + 1 < text.line_count() {
            let end = text.line_range(last).end;
            let next_start = text.line_start(last + 1);
            let covering = self
                .replaced(end..next_start)
                .filter(|replaced| replaced.range.start <= end && replaced.range.end >= next_start)
                .map(|replaced| replaced.range.end)
                .max();
            match covering {
                Some(end) => last = text.row_at(end),
                None => break,
            }
        }
        LineSpan {
            rows: first..last + 1,
            range: text.line_start(first)..text.line_range(last).end,
        }
    }

    /// The character or widget the caret crosses when it moves forward from `offset`.
    pub fn unit_after(&self, offset: usize) -> Option<Range<usize>> {
        let mut offset = offset;
        while offset < self.text.len() {
            let replaced = self
                .replacements(offset..offset)
                .into_iter()
                .find(|replaced| replaced.range.start <= offset && offset < replaced.range.end);
            match replaced {
                Some(replaced) if *replaced.replacement == Replacement::Hidden => {
                    offset = replaced.range.end;
                }
                Some(replaced) => return Some(replaced.range),
                None => return Some(offset..self.text.next_grapheme(offset)),
            }
        }
        None
    }

    /// The character or widget the caret crosses when it moves backward from `offset`.
    pub fn unit_before(&self, offset: usize) -> Option<Range<usize>> {
        let mut offset = offset;
        while offset > self.start {
            let replaced = self
                .replacements(offset..offset)
                .into_iter()
                .find(|replaced| replaced.range.start < offset && offset <= replaced.range.end);
            match replaced {
                Some(replaced) if *replaced.replacement == Replacement::Hidden => {
                    offset = replaced.range.start;
                }
                Some(replaced) => return Some(replaced.range),
                None => return Some(self.text.previous_grapheme(offset)..offset),
            }
        }
        None
    }

    /// Moves an offset out of the middle of a character or of replaced text.
    pub fn clip(&self, offset: usize, bias: Bias) -> usize {
        let offset = self.text.clip_offset(offset, bias);
        let around = self
            .replacements(offset..offset)
            .into_iter()
            .find(|replaced| replaced.range.start < offset && offset < replaced.range.end);
        match (around, bias) {
            (Some(replaced), Bias::Left) => replaced.range.start,
            (Some(replaced), Bias::Right) => replaced.range.end,
            (None, _) => offset,
        }
    }

    pub fn has_rtl(&self, line: &LineSpan) -> bool {
        self.text.chunks(line.range.clone()).any(has_rtl)
    }

    /// The text style of a line before marks apply.
    pub fn line_text_style<'a>(
        &self,
        line_styles: impl IntoIterator<Item = &'a Arc<LineStyle>>,
    ) -> TextStyle {
        let mut style = self.style.text.clone();
        for line_style in line_styles {
            style.refine(&line_style.text);
        }
        style
    }

    /// Row heights guessed from text length, line styles and widget sizes, without shaping text.
    pub fn estimate_heights(
        &self,
        rows: Range<usize>,
        average_char_width: Pixels,
        sizes: &WidgetSizes,
    ) -> Vec<Pixels> {
        let line_height = self.style.text.line_height_in_pixels(self.rem_size);
        let chars_per_row = if self.wraps() {
            (self.wrap_width / average_char_width).max(1.)
        } else {
            f32::INFINITY
        };
        let mut heights = self
            .text
            .line_lengths(rows.clone())
            .map(|len| line_height * (len as f32 / chars_per_row).ceil().max(1.))
            .collect::<Vec<_>>();
        if heights.is_empty() {
            return heights;
        }
        let bytes = self.text.line_start(rows.start)
            ..self.text.line_range(rows.start + heights.len() - 1).end;
        let index = |offset: usize| self.text.row_at(offset).checked_sub(rows.start);
        let widget_height = |layer: LayerId, widget: &Widget| {
            sizes
                .get(&(layer, widget.key().clone()))
                .copied()
                .unwrap_or_else(|| widget.estimate())
                .height
        };
        let mut replaced = Vec::new();
        for decoration in self.active(bytes) {
            match decoration.kind {
                DecorationKind::Line(style) => {
                    let style = &*self.line_style(style);
                    let scaled = self.line_text_style([style]);
                    let scale = scaled.line_height_in_pixels(self.rem_size) / line_height;
                    if let Some(height) =
                        index(decoration.range.start).and_then(|index| heights.get_mut(index))
                    {
                        *height = *height * scale + style.padding.top + style.padding.bottom;
                    }
                }
                DecorationKind::Block { widget, .. } => {
                    if let Some(height) =
                        index(decoration.range.start).and_then(|index| heights.get_mut(index))
                    {
                        *height += widget_height(decoration.layer, widget);
                    }
                }
                DecorationKind::Replace(replacement) => {
                    replaced.push((decoration.range, decoration.layer, replacement));
                }
                DecorationKind::Table(style) => {
                    let first = self.text.row_at(decoration.range.start).max(rows.start);
                    let last = self.text.row_at(decoration.range.end);
                    let len = (last + 1).saturating_sub(first);
                    for height in heights.iter_mut().skip(first - rows.start).take(len) {
                        *height += style.padding.top + style.padding.bottom;
                    }
                }
                DecorationKind::Mark(_) | DecorationKind::Inline { .. } | DecorationKind::Cell => {}
            }
        }
        for (range, layer, replacement) in replaced {
            let first = self.text.row_at(range.start);
            let last = self.text.row_at(range.end);
            if let Replacement::Block(widget) = replacement
                && let Some(height) = first
                    .checked_sub(rows.start)
                    .and_then(|index| heights.get_mut(index))
            {
                *height = widget_height(layer, widget);
            }
            for row in (first + 1).max(rows.start)..=last {
                if let Some(height) = heights.get_mut(row - rows.start) {
                    *height = Pixels::ZERO;
                }
            }
        }
        let before_start = self.first_row().saturating_sub(rows.start);
        for height in heights.iter_mut().take(before_start) {
            *height = Pixels::ZERO;
        }
        heights
    }
}
