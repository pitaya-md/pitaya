//! How wide and high text is.

use css::LineHeight;
use gpui::{FontId, SharedString, TextRun, WindowTextSystem, px};
use rustc_hash::FxHashMap;

use crate::style::TextStyle;

/// How many words to remember, so that a view that shows ever new text does not grow without end.
const MAX_WORDS: usize = 100_000;

/// The widths of words that were measured before. Tables repeat most of theirs.
#[derive(Default)]
pub(crate) struct TextCache {
    fonts: FxHashMap<(FontId, u32), SizedFont>,
    words: usize,
}

#[derive(Default)]
struct SizedFont {
    widths: FxHashMap<Box<str>, f32>,
    space: f32,
    metrics: FontMetrics,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct FontMetrics {
    pub(crate) ascent: f32,
    pub(crate) descent: f32,
    pub(crate) x_height: f32,
}

impl FontMetrics {
    /// How far a line with this text reaches up and down from the baseline.
    pub(crate) fn extent(&self, style: &TextStyle) -> (f32, f32) {
        let content = self.ascent + self.descent;
        let leading = line_height(style, *self) - content;
        (self.ascent + leading / 2.0, self.descent + leading / 2.0)
    }
}

pub(crate) fn line_height(style: &TextStyle, metrics: FontMetrics) -> f32 {
    match style.line_height {
        LineHeight::Normal => metrics.ascent + metrics.descent,
        LineHeight::Number(factor) => factor * style.font_size,
        LineHeight::Px(height) => height,
    }
}

pub(crate) struct TextMeasurer<'a> {
    cache: &'a mut TextCache,
    system: &'a WindowTextSystem,
}

impl<'a> TextMeasurer<'a> {
    pub(crate) fn new(cache: &'a mut TextCache, system: &'a WindowTextSystem) -> Self {
        if cache.words > MAX_WORDS {
            *cache = TextCache::default();
        }
        Self { cache, system }
    }

    fn font(&mut self, style: &TextStyle) -> (&mut SizedFont, &mut usize) {
        let id = self.system.resolve_font(&style.font);
        let size = px(style.font_size);
        let font = self
            .cache
            .fonts
            .entry((id, style.font_size.to_bits()))
            .or_insert_with(|| SizedFont {
                widths: FxHashMap::default(),
                space: self.system.layout_width(id, size, ' ').into(),
                metrics: FontMetrics {
                    ascent: self.system.ascent(id, size).into(),
                    descent: f32::from(self.system.descent(id, size)).abs(),
                    // Some fonts do not say it, and then CSS takes half an em.
                    x_height: match self.system.x_height(id, size).into() {
                        height if height > 0.0 => height,
                        _ => f32::from(size) / 2.0,
                    },
                },
            });
        (font, &mut self.cache.words)
    }

    pub(crate) fn metrics(&mut self, style: &TextStyle) -> FontMetrics {
        self.font(style).0.metrics
    }

    /// The width of text without line breaks.
    pub(crate) fn width(&mut self, style: &TextStyle, text: &str) -> f32 {
        let system = self.system;
        let (font, words) = self.font(style);
        let trimmed = text.trim_end_matches(' ');
        let spaces = (text.len() - trimmed.len()) as f32 * font.space;
        if trimmed.is_empty() {
            return spaces;
        }
        if let Some(width) = font.widths.get(trimmed) {
            return width + spaces;
        }
        let line = system.layout_line(
            SharedString::from(trimmed.to_owned()),
            px(style.font_size),
            &[run(style, trimmed.len())],
            None,
        );
        let width = f32::from(line.width);
        font.widths.insert(trimmed.into(), width);
        *words += 1;
        width + spaces
    }

    /// The largest number of bytes of `text` that fit into `width`, at a character boundary.
    pub(crate) fn fit(&mut self, style: &TextStyle, text: &str, width: f32) -> usize {
        let line = self.system.layout_line(
            SharedString::from(text.to_owned()),
            px(style.font_size),
            &[run(style, text.len())],
            None,
        );
        if f32::from(line.width) <= width {
            return text.len();
        }
        let mut fitting = 0;
        for (index, character) in text.char_indices() {
            let end = index + character.len_utf8();
            if f32::from(line.x_for_index(end)) > width {
                break;
            }
            fitting = end;
        }
        fitting
    }
}

pub(crate) fn run(style: &TextStyle, len: usize) -> TextRun {
    TextRun {
        len,
        font: style.font.clone(),
        color: style.color,
        background_color: None,
        underline: None,
        strikethrough: None,
    }
}
