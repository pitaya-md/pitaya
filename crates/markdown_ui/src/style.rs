mod convert;

use crate::{callout::CalloutKind, highlight::Token};
use convert::{editor_style, line_style, mark_style, table_style};
use editor::{EditorStyle, LineStyle, MarkStyle};
use gpui::{App, Edges, Hsla, Pixels, StyleRefinement, px};
use markdown::{ListKind, callout_family};
pub(crate) use note_style::{ItemMarker, Mark};
use note_style::{ItemStyle, ItemStyles, NoteStyle};
use rustc_hash::FxHashMap;
use std::sync::Arc;
use theme::{CalloutTypes, Hook, HookStyle, IconPlace, Theme};
use ui::{
    FontChoice, HookRefinement, IconShape, InstalledFonts, has_picture_behind_notes, hsla,
    theme_icon,
};

/// How Markdown looks under a theme, converted once to what GPUI draws with.
#[derive(Clone, Debug)]
pub struct MarkdownStyle {
    editor: EditorStyle,
    page_color: Hsla,
    /// For text outside of headings, then for each heading level.
    marks: [Vec<Arc<MarkStyle>>; 7],
    tokens: [Arc<MarkStyle>; Token::ALL.len()],
    headings: [Arc<LineStyle>; 6],
    callouts: FxHashMap<Box<str>, CalloutStyle>,
    note: CalloutStyle,
    callout_types: Arc<CalloutTypes>,
    pub(crate) quote: Arc<LineStyle>,
    pub(crate) code: BoxLines,
    /// Code whose fences leave enough space above and below it.
    pub(crate) fenced_code: BoxLines,
    /// Lines of a comparison.
    pub(crate) added_code: BoxLines,
    pub(crate) removed_code: BoxLines,
    bullet_items: ItemStyles<Arc<LineStyle>>,
    numbered_items: ItemStyles<Arc<LineStyle>>,
    pub(crate) table: TableStyle,
    pub(crate) parts: PartStyle,
}

/// One box around several lines, which are drawn one by one.
#[derive(Clone, Debug)]
pub(crate) struct BoxLines([Arc<LineStyle>; 4]);

impl BoxLines {
    fn new(lines: &note_style::BoxLines) -> Self {
        Self(lines.map(|line| Arc::new(line_style(line))))
    }

    pub fn line(&self, is_first: bool, is_last: bool) -> &Arc<LineStyle> {
        &self.0[note_style::BoxLines::place(is_first, is_last)]
    }
}

#[derive(Clone, Debug)]
pub(crate) struct CalloutStyle {
    source: note_style::CalloutStyle,
    pub color: Hsla,
    pub lines: BoxLines,
    pub title: Arc<MarkStyle>,
    /// The one of the theme, if it has one for this type.
    pub icon: Option<IconShape>,
}

impl CalloutStyle {
    fn new(source: note_style::CalloutStyle, icon: Option<IconShape>) -> Self {
        Self {
            color: hsla(source.color),
            lines: BoxLines::new(&source.lines),
            title: Arc::new(MarkStyle {
                text: ui::text_refinement(&source.title),
                ..MarkStyle::default()
            }),
            icon,
            source,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct TableStyle {
    pub header: Arc<LineStyle>,
    pub cell: Arc<LineStyle>,
    pub look: editor::TableStyle,
}

/// Sizes and colors of the elements that stand between the text.
#[derive(Clone, Debug)]
pub(crate) struct PartStyle {
    pub line_height: Pixels,
    pub hairline: Pixels,
    pub rule: Hsla,
    pub bullet: Hsla,
    pub bullet_size: Pixels,
    pub bullet_icon_size: Pixels,
    pub bullet_icon: Option<IconShape>,
    pub checkbox: CheckboxStyle,
    pub icon_size: Pixels,
    /// For what tells where an element comes from or belongs, such as the language of code.
    pub label_size: Pixels,
    pub link: Hsla,
    pub radius: Pixels,
    pub max_image_height: Pixels,
    /// What the theme sets on pictures.
    pub image: StyleRefinement,
    /// What the theme sets on what stands for another note.
    pub note_embed: StyleRefinement,
    pub note_embed_hover: Option<StyleRefinement>,
    pub card: Hsla,
    /// For controls that stay in the background.
    pub faint: Hsla,
    pub card_text: Hsla,
}

#[derive(Clone, Debug)]
pub(crate) struct CheckboxStyle {
    pub size: Pixels,
    pub to_do: CheckboxLook,
    pub done: CheckboxLook,
}

/// The box of a task in one of its states.
#[derive(Clone, Debug)]
pub(crate) struct CheckboxLook {
    pub radius: Pixels,
    pub fill: Hsla,
    pub border: Hsla,
    pub border_width: Pixels,
    /// The fill and the border while the pointer is on it.
    pub hover: Option<(Hsla, Hsla)>,
    /// The color of what is in the box.
    pub mark: Hsla,
    /// What the theme puts in the box in place of what the app does.
    pub icon: Option<IconShape>,
}

impl CheckboxLook {
    fn new(look: &note_style::CheckboxLook, icon: Option<IconShape>) -> Self {
        Self {
            radius: px(look.radius),
            fill: hsla(look.fill),
            border: hsla(look.border),
            border_width: px(look.border_width),
            hover: look.hover.map(|(fill, border)| (hsla(fill), hsla(border))),
            mark: hsla(look.mark),
            icon,
        }
    }
}

impl MarkdownStyle {
    /// As large as the text of the interface. What a theme sets in pixels gets smaller by as much.
    pub(crate) fn for_interface(theme: &Theme, cx: &App) -> Self {
        Self::new(&note_style::for_interface(theme), cx)
    }

    pub fn new(theme: &Theme, cx: &App) -> Self {
        let fonts = InstalledFonts::new(cx);
        let note = NoteStyle::new(theme, &fonts, has_picture_behind_notes(theme, cx));
        let editor = editor_style(&note.page);
        let icon = |place| theme_icon(theme, &place, cx);
        let callout_icon = |kind: &str| icon(IconPlace::Callout(kind.into()));
        let callouts = note.callouts.into_iter().map(|(kind, style)| {
            let icon = callout_icon(&kind);
            (kind, CalloutStyle::new(style, icon))
        });
        let line = |line: &note_style::LineStyle| Arc::new(line_style(line));
        Self {
            marks: note.marks.map(|marks| {
                let marks = marks.iter();
                marks.map(|mark| Arc::new(mark_style(mark))).collect()
            }),
            tokens: Token::ALL.map(|token| Arc::new(token_style(theme, token))),
            headings: std::array::from_fn(|index| {
                Arc::new(LineStyle {
                    heading: Some(index + 1),
                    ..line_style(&note.headings[index])
                })
            }),
            callouts: callouts.collect(),
            note: CalloutStyle::new(note.note, callout_icon("note")),
            callout_types: Arc::default(),
            quote: line(&note.quote),
            code: BoxLines::new(&note.code),
            fenced_code: BoxLines::new(&note.fenced_code),
            added_code: BoxLines::new(&note.added_code),
            removed_code: BoxLines::new(&note.removed_code),
            bullet_items: note.bullet_items.map(line),
            numbered_items: note.numbered_items.map(line),
            table: table_style(&note.table),
            parts: part_style(&note.parts, theme, &fonts, &editor, icon),
            page_color: hsla(note.page.color),
            editor,
        }
    }

    /// For text inside a page that has its own space around it.
    pub(crate) fn without_gutter(mut self) -> Self {
        self.editor.padding = Edges::default();
        self
    }

    /// The look of the editor that shows a note: background, column width and plain text.
    pub fn editor_style(&self) -> &EditorStyle {
        &self.editor
    }

    /// The color next to the page, for what goes on from it.
    pub fn page_color(&self) -> Hsla {
        self.page_color
    }

    /// Changes what the theme does not decide, such as whether text wraps.
    pub fn with_editor_style(mut self, change: impl FnOnce(&mut EditorStyle)) -> Self {
        change(&mut self.editor);
        self
    }

    /// Draws the headings with a font of their own, over that of the theme.
    pub fn with_heading_font(mut self, font: &FontChoice) -> Self {
        for heading in &mut self.headings {
            let text = &mut Arc::make_mut(heading).text;
            text.font_family = Some(font.family.clone());
            text.font_fallbacks = Some(font.fallbacks.clone());
        }
        self
    }

    /// The color of the numbers in [`EditorStyle::line_numbers`].
    pub fn line_number_color(&self) -> Hsla {
        self.parts.faint
    }

    /// Adds types of callouts, and changes those that the theme has.
    pub(crate) fn with_callout_types(&self, types: Arc<CalloutTypes>) -> Self {
        let looks = types.iter().map(|(name, declared)| {
            let base = self
                .callouts
                .get(name)
                .or_else(|| self.callouts.get(&declared.name))
                .or_else(|| self.callouts.get(callout_family(&declared.name)))
                .unwrap_or(&self.note);
            let source = base.source.declared_as(declared);
            (name.clone(), CalloutStyle::new(source, base.icon.clone()))
        });
        let looks: Vec<_> = looks.collect();
        let mut style = self.clone();
        style.callouts.extend(looks);
        if let Some(note) = types.get("note") {
            let source = style.note.source.declared_as(note);
            style.note = CalloutStyle::new(source, style.note.icon);
        }
        style.callout_types = types;
        style
    }

    pub(crate) fn callout_types(&self) -> &Arc<CalloutTypes> {
        &self.callout_types
    }

    pub(crate) fn callout(&self, kind: &CalloutKind) -> &CalloutStyle {
        self.callouts
            .get(kind.name())
            .or_else(|| self.callouts.get(kind.known_as()))
            .unwrap_or(&self.note)
    }

    /// Level 0 stands for text outside of headings.
    pub(crate) fn mark(&self, mark: Mark, heading_level: usize) -> &Arc<MarkStyle> {
        &self.marks[heading_level.min(6)][mark as usize]
    }

    pub(crate) fn token(&self, token: Token) -> &Arc<MarkStyle> {
        &self.tokens[token as usize]
    }

    pub(crate) fn item(
        &self,
        list: ListKind,
        marker: ItemMarker,
        outer: Option<ItemMarker>,
    ) -> &ItemStyle<Arc<LineStyle>> {
        let items = match list {
            ListKind::Bullet => &self.bullet_items,
            ListKind::Ordered { .. } => &self.numbered_items,
        };
        items.get(marker, outer)
    }

    pub(crate) fn heading(&self, level: usize) -> &Arc<LineStyle> {
        &self.headings[level.clamp(1, 6) - 1]
    }
}

fn part_style(
    parts: &note_style::PartStyle,
    theme: &Theme,
    fonts: &InstalledFonts,
    editor: &EditorStyle,
    icon: impl Fn(IconPlace) -> Option<IconShape>,
) -> PartStyle {
    let element = |hook| Some(HookRefinement::new(theme.hooks.get(hook)?, fonts));
    let at_rest = |hook| element(hook).unwrap_or_default().rest;
    let changes = |hook| theme.hooks.get(hook).and_then(HookStyle::hover).is_some();
    PartStyle {
        line_height: editor.text.line_height_in_pixels(px(0.)),
        hairline: px(parts.hairline),
        rule: hsla(parts.rule),
        bullet: hsla(parts.bullet),
        bullet_size: px(parts.bullet_size),
        bullet_icon_size: px(parts.bullet_icon_size),
        bullet_icon: icon(IconPlace::Bullet),
        checkbox: CheckboxStyle {
            size: px(parts.checkbox_size),
            to_do: CheckboxLook::new(&parts.to_do, icon(IconPlace::OpenTask)),
            done: CheckboxLook::new(&parts.done, icon(IconPlace::DoneTask)),
        },
        icon_size: px(parts.icon_size),
        label_size: px(parts.label_size),
        link: hsla(parts.link),
        radius: px(parts.radius),
        max_image_height: px(parts.max_image_height),
        image: at_rest(Hook::Image),
        note_embed: at_rest(Hook::NoteEmbed),
        note_embed_hover: element(Hook::NoteEmbed)
            .filter(|_| changes(Hook::NoteEmbed))
            .map(|style| style.hover),
        card: hsla(parts.card),
        faint: hsla(parts.faint),
        card_text: hsla(parts.card_text),
    }
}

fn token_style(theme: &Theme, token: Token) -> MarkStyle {
    let colors = &theme.tokens.semantic.syntax;
    let token_color = match token {
        Token::Keyword => colors.keyword,
        Token::String => colors.string,
        Token::Comment => colors.comment,
        Token::Number => colors.number,
        Token::Function => colors.function,
        Token::Type => colors.r#type,
        Token::Operator => colors.operator,
        Token::Property => colors.property,
        Token::Heading => colors.heading,
        Token::Meta => colors.meta,
    };
    MarkStyle {
        text: gpui::TextStyleRefinement {
            color: Some(hsla(token_color)),
            ..Default::default()
        },
        ..MarkStyle::default()
    }
}
