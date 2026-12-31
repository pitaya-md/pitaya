use editor::{EditorStyle, LeadingBar, LineBorder, LineStyle, MarkHover, MarkStyle};
use gpui::{Background, Corners, Edges, Pixels, Refineable, TextStyle, px};
use note_style::{Fill, Page, Sides};
use std::sync::Arc;
use ui::{gradient_fill, hsla, text_refinement, underline};

fn fill(fill: Fill) -> Background {
    match fill {
        Fill::Color(color) => hsla(color).into(),
        Fill::Gradient(gradient) => gradient_fill(gradient),
    }
}

fn edges(sides: Sides) -> Edges<Pixels> {
    Edges {
        top: px(sides.top),
        right: px(sides.right),
        bottom: px(sides.bottom),
        left: px(sides.left),
    }
}

pub(super) fn editor_style(page: &Page) -> EditorStyle {
    let mut text = TextStyle::default();
    text.refine(&text_refinement(&page.text));
    EditorStyle {
        text,
        background: fill(page.background),
        caret: hsla(page.caret),
        selection: hsla(page.selection),
        search_match: hsla(page.search_match),
        selected_search_match: hsla(page.selected_search_match),
        matching_bracket: hsla(page.matching_bracket),
        caret_line: Some(hsla(page.caret_line)),
        padding: Edges::all(px(page.gutter)),
        max_text_width: Some(px(page.max_text_width)),
        ..EditorStyle::default()
    }
}

pub(super) fn line_style(line: &note_style::LineStyle) -> LineStyle {
    LineStyle {
        text: text_refinement(&line.text),
        background: line.background.map(fill),
        corner_radii: Corners {
            top_left: px(line.corners.top_left),
            top_right: px(line.corners.top_right),
            bottom_right: px(line.corners.bottom_right),
            bottom_left: px(line.corners.bottom_left),
        },
        padding: edges(line.padding),
        border: line.border.map(|border| LineBorder {
            widths: edges(border.widths),
            color: hsla(border.color),
        }),
        leading_bar: line.leading_bar.map(|bar| LeadingBar {
            width: px(bar.width),
            color: hsla(bar.color),
        }),
        hanging_indent: px(line.hanging_indent),
        heading: None,
    }
}

pub(super) fn mark_style(mark: &note_style::MarkStyle) -> MarkStyle {
    MarkStyle {
        text: text_refinement(&mark.text),
        corner_radius: px(mark.corner_radius),
        outset: px(mark.outset),
        border: mark.border.map(hsla),
        rise: px(mark.rise),
        hover: mark.hover.map(|hover| Arc::new(mark_hover(hover))),
        is_link: mark.is_link,
    }
}

fn mark_hover(hover: note_style::MarkHover) -> MarkHover {
    MarkHover {
        color: hover.color.map(hsla),
        background: hover.background.map(hsla),
        underline: hover.underline.map(underline),
    }
}

pub(super) fn table_style(table: &note_style::TableStyle) -> super::TableStyle {
    let line = |text| {
        Arc::new(LineStyle {
            text: text_refinement(text),
            ..LineStyle::default()
        })
    };
    super::TableStyle {
        header: line(&table.header),
        cell: line(&table.cell),
        look: editor::TableStyle {
            columns: Vec::new(),
            padding: edges(table.padding),
            min_column_width: px(table.min_column_width),
            separator: Some((px(table.separator_width), hsla(table.separator))),
            header_background: table.header_background.map(hsla),
            row_background: table.row_background.map(hsla),
            row_hover_background: table.row_hover_background.map(hsla),
        },
    }
}
