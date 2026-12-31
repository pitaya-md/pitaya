use css::{Color, FontWeight, Longhand};
use theme::{Hook, LineLook, Slant, TextStyle};

use crate::{
    HAIRLINE, ROOT_SIZE, em,
    hooks::{Hooks, MarkHover, pixels},
};

/// A stretch of inline Markdown.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Mark {
    Strong,
    Emphasis,
    Strikethrough,
    Highlight,
    InlineCode,
    InlineMath,
    Link,
    /// Over [`Mark::Link`], when the link leads to nothing.
    MissingLink,
    Mention,
    Tag,
    Footnote,
    /// The name of a footnote where its text is.
    FootnoteLabel,
    /// A key of the keyboard.
    Key,
    Underline,
    Subscript,
    Superscript,
    ListNumber,
    CodeLanguage,
    /// Text that only who writes the note sees.
    Comment,
    /// The text of a completed task.
    Done,
    /// Syntax that is shown.
    Syntax,
}

impl Mark {
    /// In the order of the variants, so that `mark as usize` is the place of a mark.
    pub const ALL: [Self; 21] = [
        Self::Strong,
        Self::Emphasis,
        Self::Strikethrough,
        Self::Highlight,
        Self::InlineCode,
        Self::InlineMath,
        Self::Link,
        Self::MissingLink,
        Self::Mention,
        Self::Tag,
        Self::Footnote,
        Self::FootnoteLabel,
        Self::Key,
        Self::Underline,
        Self::Subscript,
        Self::Superscript,
        Self::ListNumber,
        Self::CodeLanguage,
        Self::Comment,
        Self::Done,
        Self::Syntax,
    ];
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MarkStyle {
    pub text: TextStyle,
    /// Rounds the corners of the background.
    pub corner_radius: f32,
    /// How far the background goes beyond both ends of the text. It takes no room.
    pub outset: f32,
    /// A line around the background.
    pub border: Option<Color>,
    /// How far the text stands above its row, or below it when negative.
    pub rise: f32,
    pub hover: Option<MarkHover>,
    /// For screen readers.
    pub is_link: bool,
}

const UNDERLINE: LineLook = LineLook {
    thickness: HAIRLINE,
    ..LineLook::THIN
};

pub(crate) fn style(hooks: &Hooks, mark: Mark, font_size: f32) -> MarkStyle {
    let tokens = &hooks.theme.tokens;
    let (text, hook) = text(hooks, mark, font_size);
    let boxed = |inset, corner_radius| MarkStyle {
        outset: font_size * inset,
        corner_radius,
        border: Some(tokens.controls.hairline),
        ..MarkStyle::default()
    };
    let mut style = match mark {
        Mark::InlineCode => MarkStyle {
            border: None,
            ..boxed(em::TEXT_INSET, font_size * em::ROUNDED_TEXT)
        },
        Mark::Key => boxed(em::TEXT_INSET, font_size * em::ROUNDED_TEXT),
        Mark::Tag => boxed(em::TAG_INSET, font_size),
        Mark::Footnote | Mark::Superscript => MarkStyle {
            rise: font_size * em::RAISED,
            ..MarkStyle::default()
        },
        Mark::Subscript => MarkStyle {
            rise: -font_size * em::LOWERED,
            ..MarkStyle::default()
        },
        _ => MarkStyle {
            corner_radius: font_size * em::ROUNDED_HIGHLIGHT,
            is_link: mark == Mark::Link,
            ..MarkStyle::default()
        },
    };
    style.text = text;
    if mark == Mark::Link {
        style.hover = Some(MarkHover {
            underline: Some(UNDERLINE),
            ..MarkHover::default()
        });
    }
    if mark == Mark::Tag {
        style.text.refine(&hooks.text(Hook::MarkdownTag));
        style.hover = hooks.hover(Hook::MarkdownTag);
    }
    if let Some(hook) = hook {
        style.text.refine(&hooks.text(hook));
        if let Some(radius) = hooks.length(hook, Longhand::BorderTopLeftRadius) {
            style.corner_radius = radius;
        }
        if let Some(hover) = hooks.hover(hook) {
            style.hover = Some(hover);
        }
    }
    style
}

/// The text of a mark before the theme changes it, and the hook that does.
fn text(hooks: &Hooks, mark: Mark, font_size: f32) -> (TextStyle, Option<Hook>) {
    let tokens = &hooks.theme.tokens;
    let semantic = &tokens.semantic;
    let muted = TextStyle::colored(semantic.text.muted);
    let small = TextStyle {
        size: Some(font_size * em::SMALL_TEXT),
        ..TextStyle::default()
    };
    let in_code_font = |color| {
        let font = hooks.fonts.find(&tokens.markdown.code_font_family);
        let size = pixels(tokens.markdown.code_font_size, font_size);
        let ratio = size / pixels(tokens.sizing.editor_font_size, ROOT_SIZE);
        TextStyle {
            family: Some(font.family),
            fallbacks: Some(font.fallbacks),
            size: Some(font_size * ratio),
            ..TextStyle::colored(color)
        }
    };
    match mark {
        Mark::Strong => {
            let text = TextStyle {
                weight: Some(FontWeight::SEMIBOLD.value()),
                ..TextStyle::default()
            };
            (text, Some(Hook::Strong))
        }
        Mark::Emphasis => {
            let text = TextStyle {
                slant: Some(Slant::Italic),
                ..TextStyle::default()
            };
            (text, Some(Hook::Emphasis))
        }
        Mark::Strikethrough => {
            let text = TextStyle {
                strikethrough: Some(UNDERLINE),
                ..muted
            };
            (text, Some(Hook::Strikethrough))
        }
        Mark::Highlight => {
            let text = TextStyle {
                background_color: Some(tokens.markdown.highlight_color),
                ..TextStyle::default()
            };
            (text, Some(Hook::Highlight))
        }
        Mark::InlineCode => {
            let text = TextStyle {
                background_color: Some(tokens.controls.fill_quiet_strong),
                ..in_code_font(tokens.markdown.inline_code_color)
            };
            (text, Some(Hook::InlineCode))
        }
        Mark::InlineMath => (in_code_font(semantic.text.secondary), None),
        Mark::Link => {
            let text = TextStyle {
                underline: Some(LineLook {
                    color: Some(tokens.markdown.link_mark_color),
                    ..UNDERLINE
                }),
                ..TextStyle::colored(semantic.link.default)
            };
            (text, Some(Hook::Link))
        }
        Mark::MissingLink => (TextStyle::colored(semantic.link.broken), None),
        Mark::Mention => {
            let text = TextStyle {
                background_color: Some(semantic.accent.subtle),
                weight: Some(FontWeight::MEDIUM.value()),
                ..TextStyle::colored(semantic.accent.text)
            };
            (text, None)
        }
        Mark::Tag => {
            let text = TextStyle {
                background_color: Some(tokens.controls.fill_quiet),
                size: Some(font_size * em::BOXED_TEXT),
                weight: Some(tokens.tag.font_weight.value()),
                ..muted
            };
            (text, Some(Hook::EditorTag))
        }
        Mark::Footnote | Mark::FootnoteLabel => {
            let text = TextStyle {
                color: Some(semantic.link.default),
                weight: Some(FontWeight::MEDIUM.value()),
                ..small
            };
            (text, None)
        }
        Mark::Key => {
            let text = TextStyle {
                background_color: Some(tokens.controls.surface_raised),
                ..small
            };
            (text, None)
        }
        Mark::Underline => {
            let text = TextStyle {
                underline: Some(UNDERLINE),
                ..TextStyle::default()
            };
            (text, None)
        }
        Mark::Subscript | Mark::Superscript => (small, None),
        Mark::Comment => {
            let text = TextStyle {
                slant: Some(Slant::Italic),
                ..muted
            };
            (text, None)
        }
        Mark::CodeLanguage => {
            let text = TextStyle {
                color: muted.color,
                ..small
            };
            (text, None)
        }
        Mark::ListNumber | Mark::Done | Mark::Syntax => (muted, None),
    }
}
