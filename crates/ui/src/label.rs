use std::ops::Range;

use gpui::{
    App, FontWeight, HighlightStyle, IntoElement, ParentElement, Pixels, RenderOnce, SharedString,
    Styled, StyledText, Window, div, prelude::FluentBuilder, px, relative,
};
use theme::Hook;

use crate::{ActiveTheme, ThemeContext};

/// What a text or icon means, from which its color follows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tone {
    #[default]
    Default,
    Secondary,
    Muted,
    Accent,
    Success,
    Warning,
    Error,
}

impl Tone {
    pub fn color(self, theme: &ActiveTheme) -> gpui::Hsla {
        let colors = &theme.colors;
        match self {
            Self::Default => colors.text,
            Self::Secondary => colors.text_secondary,
            Self::Muted => colors.text_muted,
            Self::Accent => colors.accent_text,
            Self::Success => colors.success_text,
            Self::Warning => colors.warning_text,
            Self::Error => colors.error_text,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LabelSize {
    Small,
    #[default]
    Default,
    Large,
}

/// The theme's line height fits the default size.
const LARGE_LINE_HEIGHT: f32 = 1.35;

/// One line of text, cut off with an ellipsis where it does not fit.
#[derive(IntoElement)]
pub struct Label {
    text: SharedString,
    size: LabelSize,
    font_size: Option<Pixels>,
    tone: Option<Tone>,
    weight: Option<FontWeight>,
    highlights: Vec<Range<usize>>,
    is_status_item: bool,
    lines: usize,
}

impl Label {
    pub fn new(text: impl Into<SharedString>) -> Self {
        Self {
            text: text.into(),
            size: LabelSize::Default,
            font_size: None,
            tone: None,
            weight: None,
            highlights: Vec::new(),
            is_status_item: false,
            lines: 1,
        }
    }

    /// A text in the status bar.
    pub fn status_item(text: impl Into<SharedString>) -> Self {
        Self {
            is_status_item: true,
            ..Self::new(text).size(LabelSize::Small).tone(Tone::Muted)
        }
    }

    pub fn size(mut self, size: LabelSize) -> Self {
        self.size = size;
        self
    }

    /// Replaces the theme's font size, which [`size`](Self::size) starts from.
    pub(crate) fn font_size(mut self, size: Pixels) -> Self {
        self.font_size = Some(size);
        self
    }

    /// Colors the text. It otherwise has the color of what holds it.
    pub fn tone(mut self, tone: Tone) -> Self {
        self.tone = Some(tone);
        self
    }

    pub fn weight(mut self, weight: FontWeight) -> Self {
        self.weight = Some(weight);
        self
    }

    /// Lets the text go on in more lines before it is cut off.
    pub fn lines(mut self, lines: usize) -> Self {
        self.lines = lines;
        self
    }

    /// Marks ranges of bytes, such as what matches a search. They may overlap and come in any
    /// order. One that starts or ends inside a character marks all of it.
    pub fn highlights(mut self, ranges: impl IntoIterator<Item = Range<usize>>) -> Self {
        self.highlights.extend(ranges);
        self
    }
}

impl RenderOnce for Label {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let size = self.font_size.unwrap_or(theme.metrics.font_size);
        let label = div().min_w_0().overflow_x_hidden().text_ellipsis();
        let label = match self.lines {
            1 => label.whitespace_nowrap(),
            lines => label.line_clamp(lines),
        };
        let label = match self.size {
            LabelSize::Small => label.text_size(size - px(1.0)),
            LabelSize::Default => label.text_size(size),
            LabelSize::Large => label
                .text_size(size + px(3.0))
                .line_height(relative(LARGE_LINE_HEIGHT)),
        };
        label
            .when_some(self.tone, |label, tone| label.text_color(tone.color(theme)))
            .when_some(self.weight, |label, weight| label.font_weight(weight))
            .when(self.is_status_item, |label| {
                theme.refine(label, Hook::StatusbarItem)
            })
            .child({
                let mark = HighlightStyle {
                    background_color: Some(theme.colors.search_match),
                    ..HighlightStyle::default()
                };
                let ranges = whole_characters(&self.text, self.highlights);
                StyledText::new(on_one_line(self.text))
                    .with_highlights(ranges.into_iter().map(|range| (range, mark)))
            })
    }
}

/// The text with each line break as blanks of the same length, so that ranges still fit.
fn on_one_line(text: SharedString) -> SharedString {
    if text.contains(['\n', '\r']) {
        text.replace(['\n', '\r'], " ").into()
    } else {
        text
    }
}

/// The ranges in order, apart from each other, and between characters of `text`.
fn whole_characters(text: &str, mut ranges: Vec<Range<usize>>) -> Vec<Range<usize>> {
    ranges.sort_by_key(|range| range.start);
    let mut whole: Vec<Range<usize>> = Vec::with_capacity(ranges.len());
    for range in ranges {
        let range = text.floor_char_boundary(range.start)..text.ceil_char_boundary(range.end);
        match whole.last_mut() {
            _ if range.is_empty() => {}
            Some(last) if range.start <= last.end => last.end = last.end.max(range.end),
            _ => whole.push(range),
        }
    }
    whole
}
