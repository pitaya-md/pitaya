//! How the parts of a note look under a theme: colors, fonts and sizes in pixels. It knows nothing
//! of the toolkit that draws them, so that every app follows the same rules.

mod boxes;
mod hooks;
mod items;
mod marks;

use css::{Color, FontWeight, Gradient, LineHeight, Longhand, RelativeLength};
use markdown::callout_family;
use theme::{CalloutType, FontFinder, Hook, IconPlace, TextStyle, Theme};

pub use boxes::{BoxLines, Corners, Fill, LeadingBar, LineBorder, LineStyle, Sides};
use hooks::Hooks;
pub use hooks::{MarkHover, pixels};
pub use items::{ItemMarker, ItemStyle, ItemStyles};
pub use marks::{Mark, MarkStyle};

/// Proportions that themes have no token for, in multiples of the font size.
mod em {
    /// From the text of an item to the marker of a list inside of it. Markers of an outer list are
    /// in line with paragraphs. The other sizes of lists are those of the theme Minimal of Obsidian.
    pub const NESTED_LIST_LEAD: f32 = 1.25;
    /// The same inside of a task, whose text is further from its marker.
    pub const TASK_LIST_LEAD: f32 = 0.4;
    /// From the start of a bullet to the text.
    pub const BULLET_ROOM: f32 = 0.75;
    /// From the start of a checkbox to the text.
    pub const CHECKBOX_ROOM: f32 = 1.6;
    pub const DIGIT: f32 = 0.62;
    /// The dot after a number and the space after that.
    pub const NUMBER_END: f32 = 0.56;
    pub const QUOTE_INDENT: f32 = 19. / 14.;
    pub const SMALL_TEXT: f32 = 12. / 14.;
    /// Text in a box of its own, such as a tag.
    pub const BOXED_TEXT: f32 = 13. / 14.;
    pub const RAISED: f32 = 5. / 14.;
    pub const LOWERED: f32 = 3. / 14.;
    pub const HEADING_SPACE: f32 = 0.5;
    /// Above an item of a list in the built-in themes.
    pub const ITEM_SPACE: f32 = 7. / 16.;
    pub const ROUNDED_TEXT: f32 = 5. / 14.;
    pub const ROUNDED_HIGHLIGHT: f32 = 3. / 14.;
    pub const TEXT_INSET: f32 = 5. / 14.;
    pub const TAG_INSET: f32 = 7. / 14.;
    pub const HEADING_LINE_HEIGHT: f32 = 1.3;
    pub const CODE_LINE_HEIGHT: f32 = 1.6;
    pub const CHECKBOX: f32 = 16. / 14.;
    pub const BULLET: f32 = 0.3;
    /// The bullet that a theme draws.
    pub const BULLET_ICON: f32 = 0.5;
    pub const ICON: f32 = 18. / 14.;
    pub const TABLE_CELL_BLOCK: f32 = 0.5;
    pub const TABLE_CELL_INLINE: f32 = 0.875;
    pub const TABLE_COLUMN: f32 = 3.;
    pub const IMAGE_HEIGHT: f32 = 30.;
}

/// What a length without a unit of its own refers to.
const ROOT_SIZE: f32 = 16.;
const HAIRLINE: f32 = 1.;
const CHECKBOX_BORDER: f32 = 1.5;
/// How much of the text color the edge of an open check box and the bar of a quote have.
const EDGE: f32 = 0.7;
/// The width of the icon of a callout with the space after it, in multiples of the icon.
const ICON_AND_GAP: f32 = 1.5;
const CHANGED_LINE: f32 = 0.1;
const MATCHING_BRACKET: Color = Color::rgba(0x328c82, 82. / 255.);
const CARET_LINE_OPACITY: f32 = 0.02;

/// The look of everything in a note, for one theme.
#[derive(Clone, Debug, PartialEq)]
pub struct NoteStyle {
    pub page: Page,
    /// For text outside of headings, then for each heading level, in the order of [`Mark::ALL`].
    pub marks: [Vec<MarkStyle>; 7],
    pub headings: [LineStyle; 6],
    /// By type, for those that the theme knows.
    pub callouts: Vec<(Box<str>, CalloutStyle)>,
    /// Of the types that the theme does not know.
    pub note: CalloutStyle,
    pub quote: LineStyle,
    pub code: BoxLines,
    /// Code whose fences leave enough space above and below it.
    pub fenced_code: BoxLines,
    /// Lines of a comparison.
    pub added_code: BoxLines,
    pub removed_code: BoxLines,
    pub bullet_items: ItemStyles,
    pub numbered_items: ItemStyles,
    pub table: TableStyle,
    pub parts: PartStyle,
}

/// What the text of a note stands on, and plain text itself.
#[derive(Clone, Debug, PartialEq)]
pub struct Page {
    /// Sets everything that text needs to be drawn.
    pub text: TextStyle,
    pub font_size: f32,
    pub background: Fill,
    /// The color next to the page, for what goes on from it.
    pub color: Color,
    pub caret: Color,
    pub caret_line: Color,
    pub selection: Color,
    pub search_match: Color,
    pub selected_search_match: Color,
    pub matching_bracket: Color,
    /// Around the text on every side.
    pub gutter: f32,
    pub max_text_width: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CalloutStyle {
    pub color: Color,
    pub lines: BoxLines,
    pub title: TextStyle,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TableStyle {
    pub header: TextStyle,
    pub cell: TextStyle,
    /// Around the text of every cell.
    pub padding: Sides,
    pub min_column_width: f32,
    /// The line below every row but the last.
    pub separator_width: f32,
    pub separator: Color,
    pub header_background: Option<Color>,
    pub row_background: Option<Color>,
    /// Behind the row under the pointer, unless it is the header.
    pub row_hover_background: Option<Color>,
}

/// Sizes and colors of the elements that stand between the text.
#[derive(Clone, Debug, PartialEq)]
pub struct PartStyle {
    pub hairline: f32,
    pub rule: Color,
    pub bullet: Color,
    pub bullet_size: f32,
    pub bullet_icon_size: f32,
    pub checkbox_size: f32,
    pub to_do: CheckboxLook,
    pub done: CheckboxLook,
    pub icon_size: f32,
    /// For what tells where an element comes from or belongs, such as the language of code.
    pub label_size: f32,
    pub link: Color,
    pub radius: f32,
    pub max_image_height: f32,
    pub card: Color,
    /// For controls that stay in the background.
    pub faint: Color,
    pub card_text: Color,
}

/// The box of a task in one of its states.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CheckboxLook {
    pub radius: f32,
    pub fill: Color,
    pub border: Color,
    pub border_width: f32,
    /// The fill and the border while the pointer is on it.
    pub hover: Option<(Color, Color)>,
    /// The color of what is in the box.
    pub mark: Color,
}

fn faded(color: Color, opacity: f32) -> Color {
    Color {
        alpha: color.alpha * opacity,
        ..color
    }
}

/// `color` in front of `behind`, which keeps its own opacity.
fn over(color: Color, behind: Color) -> Color {
    let blend = |front: f32, back: f32| back * (1. - color.alpha) + front * color.alpha;
    Color {
        red: blend(color.red, behind.red),
        green: blend(color.green, behind.green),
        blue: blend(color.blue, behind.blue),
        alpha: behind.alpha,
    }
}

/// The theme with notes as large as the text of the interface. What it sets in pixels gets smaller
/// by as much.
pub fn for_interface(theme: &Theme) -> Theme {
    let mut theme = theme.clone();
    let sizing = &theme.tokens.sizing;
    let note = pixels(sizing.editor_font_size, ROOT_SIZE);
    let interface = pixels(sizing.ui_font_size, ROOT_SIZE);
    resize_text(&mut theme, interface, interface / note);
    theme.tokens.sizing.editor_line_height = theme.tokens.typography.ui.line_height;
    theme
}

/// The theme with notes that are `by` times as large, for a page with a zoom.
pub fn zoomed(theme: &Theme, fonts: &dyn FontFinder, by: f32) -> Theme {
    let mut zoomed = theme.clone();
    let page = page(&Hooks { theme, fonts });
    resize_text(&mut zoomed, page.font_size * by, by);
    let line_height = page.text.line_height;
    zoomed.tokens.sizing.editor_line_height =
        match line_height.unwrap_or(theme.tokens.sizing.editor_line_height) {
            LineHeight::Px(height) => LineHeight::Px(height * by),
            other => other,
        };
    let markdown = &mut zoomed.tokens.markdown;
    for length in [
        &mut markdown.block_radius,
        &mut markdown.code_padding_inline,
        &mut markdown.code_padding_block,
        &mut markdown.callout_padding_block,
        &mut markdown.callout_padding_inline_start,
        &mut markdown.callout_padding_inline_end,
    ] {
        length.fixed.px *= by;
    }
    zoomed
}

/// Gives the text of notes a size, and changes the sizes that the theme sets in pixels by as much.
fn resize_text(theme: &mut Theme, size: f32, by: f32) {
    let tokens = &mut theme.tokens;
    let headings = &mut tokens.heading;
    for length in [
        &mut tokens.markdown.code_font_size,
        &mut headings.h1_font_size,
        &mut headings.h2_font_size,
        &mut headings.h3_font_size,
        &mut headings.h4_font_size,
        &mut headings.h5_font_size,
        &mut headings.h6_font_size,
    ] {
        length.fixed.px *= by;
    }
    tokens.sizing.editor_font_size = RelativeLength::px(size);
    for hook in [
        Hook::MarkdownSurface,
        Hook::ReadingViewContent,
        Hook::Paragraph,
    ] {
        theme.hooks.forget_text_size(hook);
    }
}

impl NoteStyle {
    /// `has_picture` says whether the theme shows a picture behind the note.
    pub fn new(theme: &Theme, fonts: &dyn FontFinder, has_picture: bool) -> Self {
        let hooks = Hooks { theme, fonts };
        let tokens = &theme.tokens;
        let page = page(&hooks);
        let font_size = page.font_size;
        let muted = tokens.semantic.text.muted;
        let radius = pixels(tokens.markdown.block_radius, font_size);

        let mut quote = LineStyle {
            text: TextStyle::colored(muted),
            leading_bar: Some(LeadingBar {
                width: HAIRLINE,
                color: faded(muted, EDGE),
            }),
            padding: Sides::leading(font_size * em::QUOTE_INDENT),
            ..LineStyle::default()
        };
        hooks.refine_line(Hook::Blockquote, &mut quote);

        let headings = [1, 2, 3, 4, 5, 6].map(|level| heading(&hooks, level, font_size));
        let marks = std::array::from_fn(|level| {
            let heading = level.checked_sub(1).map(|heading| &headings[heading]);
            let size = heading.and_then(|heading| heading.text.size);
            let size = size.unwrap_or(font_size);
            let style = |mark| marks::style(&hooks, mark, size);
            Mark::ALL.into_iter().map(style).collect()
        });

        let code = code_block(&hooks, font_size, radius);
        let mut fenced_code = code.clone();
        fenced_code.padding.top /= 2.;
        fenced_code.padding.bottom /= 2.;
        let changed_code = |color: Color| {
            let mut line = code.clone();
            let ground = over(faded(color, CHANGED_LINE), tokens.semantic.bg.code);
            line.background = Some(Fill::Color(ground));
            line.text.color = Some(color);
            BoxLines::new(&line)
        };

        Self {
            marks,
            headings,
            callouts: callouts(&hooks, font_size, radius),
            note: callout(&hooks, note_colors(theme), font_size, radius),
            quote,
            code: BoxLines::new(&code),
            fenced_code: BoxLines::new(&fenced_code),
            added_code: changed_code(tokens.status.success_foreground),
            removed_code: changed_code(tokens.status.error_foreground),
            bullet_items: items::styles(
                &hooks,
                Hook::UnorderedList,
                Hook::UnorderedListItem,
                font_size,
            ),
            numbered_items: items::styles(
                &hooks,
                Hook::OrderedList,
                Hook::OrderedListItem,
                font_size,
            ),
            table: table(&hooks, font_size),
            parts: parts(&hooks, font_size, radius, has_picture),
            page,
        }
    }
}

impl CalloutStyle {
    /// The look with what a declared type changes of it.
    pub fn declared_as(&self, declared: &CalloutType) -> Self {
        let mut style = self.clone();
        if let Some(color) = declared.color {
            style.color = color;
            style.title.color = Some(color);
        }
        if let Some(ground) = declared.background_color {
            style.lines.set_background(Fill::Color(ground));
        }
        style
    }
}

impl CheckboxLook {
    /// The look with what the theme sets on a box of `size`.
    fn themed(self, hooks: &Hooks, hook: Hook, size: f32) -> Self {
        let mark = hooks.text_within(hook, Hook::UnorderedListItem).color;
        let fill = hooks.hover_color(hook, Longhand::BackgroundColor);
        let border = hooks.hover_color(hook, Longhand::BorderTopColor);
        let is_hovered = fill.is_some() || border.is_some();
        let own_fill = hooks.color(hook, Longhand::BackgroundColor);
        let own_border = hooks.color(hook, Longhand::BorderTopColor);
        let is_themed = own_fill.is_some() || own_border.is_some();
        Self {
            hover: match is_hovered {
                true => Some((fill.unwrap_or(self.fill), border.unwrap_or(self.border))),
                false => self.hover.filter(|_| !is_themed),
            },
            radius: hooks
                .length_of(hook, Longhand::BorderTopLeftRadius, size)
                .unwrap_or(self.radius),
            fill: own_fill.unwrap_or(self.fill),
            border: own_border.unwrap_or(self.border),
            border_width: hooks
                .length(hook, Longhand::BorderTopWidth)
                .unwrap_or(self.border_width),
            mark: mark.unwrap_or(self.mark),
        }
    }
}

fn page(hooks: &Hooks) -> Page {
    let tokens = &hooks.theme.tokens;
    let font = hooks.fonts.find(&tokens.fonts.editor);
    let font_size = pixels(tokens.sizing.editor_font_size, ROOT_SIZE);
    let mut text = TextStyle {
        color: Some(tokens.semantic.text.primary),
        family: Some(font.family),
        fallbacks: Some(font.fallbacks),
        size: Some(font_size),
        weight: Some(tokens.typography.editor.font_weight.value()),
        line_height: Some(tokens.sizing.editor_line_height),
        ..TextStyle::default()
    };
    for hook in [
        Hook::MarkdownSurface,
        Hook::ReadingViewContent,
        Hook::Paragraph,
    ] {
        text.refine(&hooks.text(hook).without_background());
    }
    let gutter = pixels(tokens.markdown.content_gutter, font_size);
    Page {
        font_size: text.size.unwrap_or(font_size),
        text,
        background: match page_gradient(hooks) {
            Some(gradient) => Fill::Gradient(gradient),
            None => Fill::Color(page_color(hooks)),
        },
        color: page_color(hooks),
        caret: tokens.semantic.text.caret,
        caret_line: faded(tokens.semantic.text.primary, CARET_LINE_OPACITY),
        selection: tokens.semantic.selection.background,
        search_match: tokens.semantic.selection.search_match,
        selected_search_match: tokens.semantic.selection.search_match_active,
        matching_bracket: MATCHING_BRACKET,
        gutter,
        max_text_width: pixels(tokens.markdown.content_width, font_size) - gutter * 2.,
    }
}

fn page_gradient(hooks: &Hooks) -> Option<Gradient> {
    let content = Hook::ReadingViewContent;
    if hooks.text(content).background_color.is_some() {
        return hooks.gradient(content);
    }
    hooks
        .gradient(content)
        .or_else(|| hooks.gradient(Hook::MarkdownSurface))
}

/// The color of the page, which is the one at its top where it is a gradient.
fn page_color(hooks: &Hooks) -> Color {
    if let Some(gradient) = page_gradient(hooks) {
        return gradient.color_at(0.5 + 0.5 * gradient.angle.to_radians().cos());
    }
    let background = |hook| hooks.text(hook).background_color;
    background(Hook::ReadingViewContent)
        .or_else(|| background(Hook::MarkdownSurface))
        .unwrap_or(hooks.theme.tokens.semantic.bg.primary)
}

fn heading(hooks: &Hooks, level: usize, font_size: f32) -> LineStyle {
    let tokens = &hooks.theme.tokens.heading;
    let (hook, size, color) = match level {
        1 => (Hook::Heading1, tokens.h1_font_size, tokens.h1_color),
        2 => (Hook::Heading2, tokens.h2_font_size, tokens.h2_color),
        3 => (Hook::Heading3, tokens.h3_font_size, tokens.h3_color),
        4 => (Hook::Heading4, tokens.h4_font_size, tokens.h4_color),
        5 => (Hook::Heading5, tokens.h5_font_size, tokens.h5_color),
        _ => (Hook::Heading6, tokens.h6_font_size, tokens.h6_color),
    };
    let mut style = LineStyle {
        text: TextStyle {
            size: Some(pixels(size, font_size)),
            weight: Some(tokens.font_weight.value()),
            line_height: Some(LineHeight::Number(em::HEADING_LINE_HEIGHT)),
            ..TextStyle::colored(color)
        },
        padding: Sides {
            top: font_size * em::HEADING_SPACE,
            ..Sides::default()
        },
        ..LineStyle::default()
    };
    hooks.refine_line(hook, &mut style);
    style
}

fn code_block(hooks: &Hooks, font_size: f32, radius: f32) -> LineStyle {
    let tokens = &hooks.theme.tokens;
    let font = hooks.fonts.find(&tokens.markdown.code_font_family);
    let inline = pixels(tokens.markdown.code_padding_inline, font_size);
    let block = pixels(tokens.markdown.code_padding_block, font_size);
    let mut style = LineStyle {
        text: TextStyle {
            family: Some(font.family),
            fallbacks: Some(font.fallbacks),
            size: Some(pixels(tokens.markdown.code_font_size, font_size)),
            line_height: Some(LineHeight::Number(em::CODE_LINE_HEIGHT)),
            ..TextStyle::colored(tokens.semantic.text.primary)
        },
        background: Some(Fill::Color(tokens.semantic.bg.code)),
        corners: Corners::all(radius),
        border: Some(LineBorder {
            widths: Sides::all(HAIRLINE),
            color: tokens.controls.hairline,
        }),
        padding: Sides {
            top: block,
            bottom: block,
            left: inline,
            right: inline,
        },
        ..LineStyle::default()
    };
    hooks.refine_line(Hook::CodeBlock, &mut style);
    let background = style.background;
    hooks.refine_line(Hook::CodeBlockCode, &mut style);
    style.background = background;
    style
}

fn note_colors(theme: &Theme) -> theme::Callout {
    let accent = &theme.tokens.semantic.accent;
    let known = theme.tokens.markdown.callouts.get("note");
    known.unwrap_or(theme::Callout {
        color: accent.default,
        background_color: accent.subtle,
    })
}

fn callout(hooks: &Hooks, colors: theme::Callout, font_size: f32, radius: f32) -> CalloutStyle {
    let tokens = &hooks.theme.tokens;
    let color = colors.color;
    let block = pixels(tokens.markdown.callout_padding_block, font_size);
    let inline = pixels(tokens.markdown.callout_padding_inline_end, font_size);
    let mut lines = LineStyle {
        background: Some(Fill::Color(colors.background_color)),
        corners: Corners::all(radius),
        padding: Sides {
            top: block,
            bottom: block,
            left: inline,
            right: inline,
        },
        ..LineStyle::default()
    };
    hooks.refine_box(Hook::Callout, &mut lines, color);
    let mut title = TextStyle {
        weight: Some(tokens.heading.font_weight.value()),
        ..TextStyle::colored(color)
    };
    title.refine(&hooks.text_within(Hook::CalloutTitle, Hook::Callout));
    CalloutStyle {
        color: title.color.unwrap_or(color),
        lines: BoxLines::new(&lines).with_title(font_size * em::ICON * ICON_AND_GAP, block / 3.),
        title,
    }
}

fn callouts(hooks: &Hooks, font_size: f32, radius: f32) -> Vec<(Box<str>, CalloutStyle)> {
    let theme = hooks.theme;
    let known = &theme.tokens.markdown.callouts;
    let style = |colors| callout(hooks, colors, font_size, radius);
    let mut callouts: Vec<(Box<str>, _)> = known
        .iter()
        .map(|(kind, colors)| (kind.into(), style(colors)))
        .collect();
    // A type that is another name of one, such as `caution`, can have an icon of its own.
    for place in theme.icons.keys() {
        if let IconPlace::Callout(kind) = place
            && !callouts.iter().any(|(known, _)| known == kind)
        {
            let colors = known.get(callout_family(kind));
            let own = style(colors.unwrap_or_else(|| note_colors(theme)));
            callouts.push((kind.clone(), own));
        }
    }
    callouts
}

fn table(hooks: &Hooks, font_size: f32) -> TableStyle {
    let tokens = &hooks.theme.tokens;
    let mut header = TextStyle {
        size: Some(font_size * em::BOXED_TEXT),
        weight: Some(FontWeight::MEDIUM.value()),
        ..TextStyle::colored(tokens.semantic.text.muted)
    };
    for hook in [
        Hook::Table,
        Hook::TableHead,
        Hook::TableHeadRow,
        Hook::TableHeadCell,
    ] {
        header.refine(&hooks.text(hook));
    }
    let mut cell = TextStyle::default();
    for hook in [
        Hook::Table,
        Hook::TableBody,
        Hook::TableRow,
        Hook::TableCell,
    ] {
        cell.refine(&hooks.text(hook));
    }
    let block = font_size * em::TABLE_CELL_BLOCK;
    let inline = font_size * em::TABLE_CELL_INLINE;
    let padding = |property, default| hooks.length(Hook::TableCell, property).unwrap_or(default);
    TableStyle {
        header_background: header.background_color,
        row_background: cell.background_color,
        header: header.without_background(),
        cell: cell.without_background(),
        padding: Sides {
            top: padding(Longhand::PaddingTop, block),
            right: padding(Longhand::PaddingRight, inline),
            bottom: padding(Longhand::PaddingBottom, block),
            left: padding(Longhand::PaddingLeft, 0.),
        },
        min_column_width: font_size * em::TABLE_COLUMN,
        separator_width: HAIRLINE,
        separator: hooks
            .color(Hook::TableCell, Longhand::BorderBottomColor)
            .or_else(|| hooks.color(Hook::TableRow, Longhand::BorderBottomColor))
            .unwrap_or(tokens.controls.hairline),
        row_hover_background: hooks.hover(Hook::TableRow).and_then(|row| row.background),
    }
}

fn parts(hooks: &Hooks, font_size: f32, radius: f32, has_picture: bool) -> PartStyle {
    let tokens = &hooks.theme.tokens;
    let text = &tokens.semantic.text;
    let accent = tokens.semantic.accent.default;
    let checkbox_size = (font_size * em::CHECKBOX).round();
    let to_do = CheckboxLook {
        radius: checkbox_size / 2.,
        fill: Color::TRANSPARENT,
        border: match has_picture {
            true => text.muted,
            false => faded(text.muted, EDGE),
        },
        border_width: CHECKBOX_BORDER,
        hover: Some((Color::TRANSPARENT, accent)),
        mark: text.muted,
    };
    let done = CheckboxLook {
        radius: checkbox_size / 2.,
        fill: accent,
        border: Color::TRANSPARENT,
        border_width: 0.,
        hover: None,
        mark: text.on_accent,
    };
    PartStyle {
        hairline: HAIRLINE,
        rule: hooks
            .color(Hook::Rule, Longhand::BorderTopColor)
            .unwrap_or(tokens.controls.hairline),
        bullet: text.muted,
        bullet_size: font_size * em::BULLET,
        bullet_icon_size: font_size * em::BULLET_ICON,
        checkbox_size,
        to_do: to_do.themed(hooks, Hook::TaskCheckbox, checkbox_size),
        done: done.themed(hooks, Hook::CheckedTaskCheckbox, checkbox_size),
        icon_size: font_size * em::ICON,
        label_size: font_size * em::BOXED_TEXT,
        link: tokens.semantic.link.default,
        radius,
        max_image_height: font_size * em::IMAGE_HEIGHT,
        card: tokens.controls.fill_quiet,
        faint: text.muted,
        card_text: text.secondary,
    }
}
