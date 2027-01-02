//! What the parts of the text are for a screen reader: headings, links and tables.

use super::{Run, Told};
use crate::{
    decoration::DecorationKind,
    display::{Display, LineSpan},
    table::TableRow,
    view::Editor,
};
use gpui::{
    AnyElement, Div, Entity, InteractiveElement, IntoElement, Modifiers, ParentElement, Role,
    Stateful, StatefulInteractiveElement, accesskit::Action, div, prelude::FluentBuilder,
};
use language::tr;
use std::ops::Range;
use text::Selections;

/// A stretch of runs that is one thing for the reader. It has runs or other passages, not both.
pub(crate) struct Passage {
    part: Part,
    runs: Range<usize>,
    children: Vec<Passage>,
    /// Where it starts in the text.
    start: usize,
    /// The number of lines on the screen whose widgets come before the end of this passage.
    pub lines_with_widgets: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Part {
    Text,
    Heading(usize),
    Link,
    Table { rows: usize, columns: usize },
    Row(usize),
    Cell { column: usize, is_header: bool },
}

/// What is in the lines that were looked up together.
#[derive(Default)]
pub(super) struct Parts {
    /// Where a line starts, and the level of its heading.
    headings: Vec<(usize, usize)>,
    links: Vec<Range<usize>>,
    has_table: bool,
}

/// What a line is, and where its runs have to end because something else starts there.
pub(super) struct LineParts {
    heading: Option<usize>,
    links: Vec<Range<usize>>,
    row: Option<TableRow>,
    pub breaks: Vec<usize>,
}

impl Parts {
    pub fn new(display: &Display, range: Range<usize>) -> Self {
        let mut parts = Self::default();
        if display.is_source {
            return parts;
        }
        for decoration in display.active(range) {
            match decoration.kind {
                DecorationKind::Mark(style) if style.is_link => parts.links.push(decoration.range),
                DecorationKind::Line(style) => {
                    let heading = style.heading.map(|level| (decoration.range.start, level));
                    parts.headings.extend(heading);
                }
                DecorationKind::Table(_) => parts.has_table = true,
                _ => {}
            }
        }
        parts.links.sort_by_key(|link| link.start);
        parts.links.dedup_by(|link, last| {
            let goes_on = link.start <= last.end;
            if goes_on {
                last.end = last.end.max(link.end);
            }
            goes_on
        });
        parts
    }

    /// The line with a caret is only text: it shows its Markdown, and the systems do not hear of
    /// what is typed inside of another part. Nobody types while `carets` is `None`, so then there
    /// is time for the links and tables that are not on the screen too.
    pub fn line(
        &self,
        display: &Display,
        span: &LineSpan,
        is_on_screen: bool,
        carets: Option<&Selections>,
    ) -> LineParts {
        let has_all = is_on_screen || carets.is_none();
        let has_caret = |range: &Range<usize>| {
            carets.is_some_and(|carets| {
                let mut heads = carets.iter().map(|selection| selection.head);
                heads.any(|head| range.start <= head && head <= range.end)
            })
        };
        let row = (self.has_table && has_all)
            .then(|| display.table_row(span.rows.start))
            .flatten()
            .filter(|row| !has_caret(&(row.table.start.min(span.range.start)..row.table.end)));
        let mut parts = LineParts {
            heading: None,
            links: Vec::new(),
            row,
            breaks: Vec::new(),
        };
        if has_caret(&span.range) || (has_all && self.is_in_table(display, span, &parts)) {
            return parts;
        }
        let headings = self.headings.iter();
        let mut headings =
            headings.filter(|(start, _)| (span.range.start..=span.range.end).contains(start));
        parts.heading = headings.next().map(|(_, level)| *level);
        if !has_all {
            return parts;
        }
        let first = self
            .links
            .partition_point(|link| link.end <= span.range.start);
        let links = self.links[first..].iter();
        let links = links.take_while(|link| link.start < span.range.end);
        parts.links = links.cloned().collect();
        let cells = parts.row.iter().flat_map(|row| row.cells.iter().skip(1));
        let edges = parts.links.iter().flat_map(|link| [link.start, link.end]);
        parts.breaks = cells
            .map(|cell| cell.source.start)
            .chain(edges)
            .filter(|offset| span.range.start < *offset)
            .collect();
        parts.breaks.sort_unstable();
        parts
    }

    /// Whether the line is in a table that is told as text, because a caret is in it.
    fn is_in_table(&self, display: &Display, span: &LineSpan, parts: &LineParts) -> bool {
        self.has_table && parts.row.is_none() && display.table_row(span.rows.start).is_some()
    }
}

impl Passage {
    fn new(part: Part, runs: Range<usize>, start: usize) -> Self {
        Self {
            part,
            runs,
            children: Vec::new(),
            start,
            lines_with_widgets: 0,
        }
    }

    /// Adds a line with the runs `runs` of `all`. `lines_with_widgets` is given when the line is on
    /// the screen and has widgets.
    pub(super) fn add_line(
        passages: &mut Vec<Self>,
        display: &Display,
        line: &LineParts,
        all: &[Run],
        runs: Range<usize>,
        lines_with_widgets: Option<usize>,
    ) {
        let start = all[runs.start].range.start;
        let count = passages.len();
        if let Some(row) = &line.row {
            let text = &display.text;
            let rows = text.row_at(row.table.start)..text.row_at(row.table.end);
            let columns = row.style.columns.len().max(row.cells.len());
            let part = Part::Table {
                rows: rows.len(),
                columns,
            };
            let is_same = passages.last().is_some_and(|last| {
                matches!(last.part, Part::Table { .. }) && last.start == row.table.start
            });
            if !is_same {
                passages.push(Self::new(part, runs.clone(), row.table.start));
            }
            // The line below the first row is not shown, and not a row.
            let index = (text.row_at(row.line.start) - rows.start).saturating_sub(1);
            if let Some(table) = passages.last_mut() {
                let row = Self::row(row, index, &line.links, all, runs);
                table.children.push(row);
                table.lines_with_widgets = lines_with_widgets.unwrap_or(table.lines_with_widgets);
            }
            return;
        }
        if let Some(level) = line.heading {
            let mut heading = Self::new(Part::Heading(level), runs.clone(), start);
            if !line.links.is_empty() {
                heading.children = Self::inline(&line.links, all, runs);
            }
            passages.push(heading);
        } else {
            for passage in Self::inline(&line.links, all, runs) {
                let goes_on = lines_with_widgets.is_none() || passages.len() > count;
                match passages.last_mut() {
                    Some(last)
                        if last.part == Part::Text && passage.part == Part::Text && goes_on =>
                    {
                        last.runs.end = passage.runs.end;
                    }
                    _ => passages.push(passage),
                }
            }
        }
        if let Some(first) = passages.get_mut(count) {
            first.lines_with_widgets = lines_with_widgets.unwrap_or_default();
        }
    }

    fn row(
        row: &TableRow,
        index: usize,
        links: &[Range<usize>],
        all: &[Run],
        runs: Range<usize>,
    ) -> Self {
        let mut told = Self::new(Part::Row(index), runs.clone(), row.line.start);
        let mut start = runs.start;
        for (column, cell) in row.cells.iter().enumerate() {
            let next = row.cells.get(column + 1).map(|cell| cell.source.start);
            let end = next.map_or(runs.end, |next| {
                let of_cell = all[start..runs.end].iter();
                start + of_cell.take_while(|run| run.first() < next).count()
            });
            let part = Part::Cell {
                column,
                is_header: row.is_first(),
            };
            let mut passage = Self::new(part, start..end, cell.source.start);
            let is_inside = |link: &Range<usize>| {
                cell.source.start <= link.start && link.end <= cell.source.end
            };
            if links.iter().any(is_inside) {
                passage.children = Self::inline(links, all, start..end);
            }
            told.children.push(passage);
            start = end;
        }
        told
    }

    /// Links, and the text between them.
    fn inline(links: &[Range<usize>], all: &[Run], runs: Range<usize>) -> Vec<Self> {
        let mut passages = Vec::<Self>::new();
        for index in runs {
            let start = all[index].first();
            let link = links.iter().find(|link| link.contains(&start));
            let (part, start) = link.map_or((Part::Text, start), |link| (Part::Link, link.start));
            match passages.last_mut() {
                Some(last) if last.part == part && (part == Part::Text || last.start == start) => {
                    last.runs.end = index + 1;
                }
                _ => passages.push(Self::new(part, index..index + 1, start)),
            }
        }
        passages
    }

    /// An element that nobody sees. AccessKit only nests what comes from an element.
    pub fn into_element(self, id: &mut usize, editor: &Entity<Editor>, told: &Told) -> AnyElement {
        self.element(id, editor, told).into_any_element()
    }

    fn element(self, id: &mut usize, editor: &Entity<Editor>, told: &Told) -> Stateful<Div> {
        *id += 1;
        let (part, start) = (self.part, self.start);
        let element = div().id(("passage", *id)).role(match part {
            Part::Text => Role::Group,
            Part::Heading(_) => Role::Heading,
            Part::Link => Role::Link,
            Part::Table { .. } => Role::Table,
            Part::Row(_) => Role::Row,
            Part::Cell {
                is_header: true, ..
            } => Role::ColumnHeader,
            Part::Cell { .. } => Role::Cell,
        });
        let element = match part {
            Part::Text => element,
            Part::Heading(level) => element.aria_level(level),
            Part::Link => {
                let editor = editor.clone();
                element.on_a11y_action(Action::Click, move |_, _, cx| {
                    if let Some(links) = editor.read(cx).links.clone() {
                        links.open(start, &Modifiers::default(), cx);
                    }
                })
            }
            Part::Table { rows, columns } => {
                element.aria_row_count(rows).aria_column_count(columns)
            }
            Part::Row(index) => element.aria_row_index(index),
            Part::Cell { column, .. } => element.aria_column_index(column),
        };
        let is_named = !matches!(part, Part::Text | Part::Table { .. } | Part::Row(_));
        let name = is_named.then(|| told.borrow().text(self.runs.clone()));
        let has_children = !self.children.is_empty();
        let children = self.children.into_iter();
        let children = children.map(|child| child.element(id, editor, told));
        let (runs, told) = (self.runs, told.clone());
        element
            .when_some(name, |element, name| element.aria_label(name))
            .children(children.collect::<Vec<_>>())
            .a11y_synthetic_children(move |builder| {
                let mut told = told.borrow_mut();
                if part == Part::Text {
                    // Leaves the text to what is around it. An element cannot have this role.
                    builder.parent_node().set_role(Role::GenericContainer);
                }
                if let Some(area) = told.area(runs.clone()) {
                    builder.parent_node().set_bounds(area);
                }
                #[cfg(target_os = "macos")]
                if let Part::Heading(level) = part {
                    let description = tr!("heading level {level}");
                    builder.parent_node().set_role_description(description);
                }
                if !has_children {
                    told.tell(runs, builder);
                }
            })
    }
}
