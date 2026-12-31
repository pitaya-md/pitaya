//! The colors of code. They are a layer of their own, which a job in the background fills, so that
//! no key waits for them.

use super::LivePreview;
use crate::highlight::{Language, Token, highlight};
use editor::{
    Bias, ChangeSet, Decoration, DecorationError, DecorationSet, Editor, LayerId, Snapshot,
};
use gpui::{AppContext, Context, Task};
use std::ops::Range;

/// A code block in a language that has colors.
#[derive(Clone, Debug)]
pub(super) struct Code {
    pub start: usize,
    pub language: &'static Language,
    pub lines: Vec<Range<usize>>,
}

/// The parts of a note that were decorated again, and the code in them.
#[derive(Default)]
pub(super) struct Uncolored {
    pub ranges: Vec<Range<usize>>,
    pub code: Vec<Code>,
}

impl Uncolored {
    /// Adds a range with its code. It takes the place of what is known about it.
    pub fn add(&mut self, range: Range<usize>, code: Vec<Code>) {
        self.ranges
            .retain(|known| known.start < range.start || range.end < known.end);
        self.code.retain(|known| !range.contains(&known.start));
        self.ranges.push(range);
        self.code.extend(code);
    }

    pub fn map(&mut self, changes: &ChangeSet) {
        for range in &mut self.ranges {
            *range = widened(range, changes);
        }
        for code in &mut self.code {
            code.start = changes.map_offset(code.start, Bias::Right);
            for line in &mut code.lines {
                *line = widened(line, changes);
            }
        }
    }
}

fn widened(range: &Range<usize>, changes: &ChangeSet) -> Range<usize> {
    let start = changes.map_offset(range.start, Bias::Left);
    start..changes.map_offset(range.end, Bias::Right).max(start)
}

/// The language that the text after a fence names.
pub(super) fn language(info: &str) -> Option<&'static Language> {
    Language::named(language_name(info))
}

pub(super) fn language_name(info: &str) -> &str {
    let name = info.trim_start_matches(['{', '.', ' ']);
    let end = name.find([' ', '\t', ',', '{', '}', ':']);
    &name[..end.unwrap_or(name.len())]
}

/// The tokens of a code block, line by line.
fn tokens(text: &Snapshot, code: &Code) -> Vec<(Range<usize>, Token)> {
    let mut source = String::new();
    let mut starts = Vec::with_capacity(code.lines.len());
    for line in &code.lines {
        starts.push(source.len());
        source.push_str(&text.slice(line.clone()));
        source.push('\n');
    }
    let mut tokens = Vec::new();
    let mut row = 0;
    for (range, token) in highlight(&source, code.language) {
        while starts.get(row + 1).is_some_and(|next| *next <= range.start) {
            row += 1;
        }
        for (start, line) in starts.iter().zip(&code.lines).skip(row) {
            if *start >= range.end {
                break;
            }
            let from = range.start.max(*start) - start;
            let to = (range.end - start).min(line.len());
            if from < to {
                tokens.push((line.start + from..line.start + to, token));
            }
        }
    }
    tokens
}

/// Colors for the ranges of a text, which are in order and apart from each other.
struct Colored {
    text: Snapshot,
    ranges: Vec<Range<usize>>,
    tokens: Vec<(Range<usize>, Token)>,
}

impl Colored {
    fn new(text: Snapshot, uncolored: Uncolored) -> Self {
        let Uncolored {
            mut ranges,
            mut code,
        } = uncolored;
        ranges.sort_unstable_by_key(|range| range.start);
        ranges.dedup_by(|next, range| {
            let touches = next.start <= range.end;
            if touches {
                range.end = range.end.max(next.end);
            }
            touches
        });
        code.sort_unstable_by_key(|code| code.start);
        Self {
            tokens: code.iter().flat_map(|code| tokens(&text, code)).collect(),
            ranges,
            text,
        }
    }
}

pub(super) struct CodeColors {
    pub layer: LayerId,
    waiting: Vec<(Snapshot, Uncolored)>,
    job: Option<Task<()>>,
}

impl CodeColors {
    pub fn new(editor: &mut Editor) -> Self {
        Self {
            layer: editor.add_decoration_layer(0),
            waiting: Vec::new(),
            job: None,
        }
    }
}

impl LivePreview {
    /// Colors what was decorated again in `text`.
    pub(super) fn color(&mut self, text: Snapshot, uncolored: Uncolored, cx: &mut Context<Self>) {
        let has_colors = || {
            let shown = self.editor.read(cx).decorations(self.colors.layer);
            shown.is_some_and(|shown| !shown.is_empty())
        };
        if uncolored.code.is_empty() && self.colors.job.is_none() && !has_colors() {
            return;
        }
        self.colors.waiting.push((text, uncolored));
        self.start_coloring(cx);
    }

    fn start_coloring(&mut self, cx: &mut Context<Self>) {
        if self.colors.job.is_some() || self.colors.waiting.is_empty() {
            return;
        }
        let waiting = std::mem::take(&mut self.colors.waiting);
        let colored = cx.background_spawn(async move {
            let colored = waiting.into_iter();
            colored
                .map(|(text, uncolored)| Colored::new(text, uncolored))
                .collect::<Vec<_>>()
        });
        self.colors.job = Some(cx.spawn(async move |this, cx| {
            let colored = colored.await;
            this.update(cx, |this, cx| {
                this.colors.job = None;
                this.show_colors(colored, cx);
                this.start_coloring(cx);
            })
            .unwrap_or_else(|error| log::debug!("the preview is gone: {error}"));
        }));
    }

    fn show_colors(&mut self, colored: Vec<Colored>, cx: &mut Context<Self>) {
        let layer = self.colors.layer;
        let style = self.context.style.clone();
        let result = self.editor.update(cx, |editor, cx| {
            let Some(shown) = editor.decorations(layer) else {
                return Ok(());
            };
            let buffer = editor.buffer().read(cx);
            let mut shown = shown.map(&buffer.changes_since(shown.base()), &buffer.snapshot());
            for colored in colored {
                let changes = buffer.changes_since(&colored.text);
                let mut tokens = colored.tokens.iter().peekable();
                for range in &colored.ranges {
                    let mut marks = Vec::new();
                    while let Some((token, kind)) =
                        tokens.next_if(|(token, _)| token.start < range.end)
                    {
                        let start = changes.map_offset(token.start, Bias::Right);
                        let end = changes.map_offset(token.end, Bias::Left);
                        if start < end {
                            marks.push(Decoration::mark(start..end, style.token(*kind).clone()));
                        }
                    }
                    shown = shown.splice(widened(range, &changes), marks)?;
                }
            }
            editor.set_decorations(layer, shown, cx);
            Ok::<_, DecorationError>(())
        });
        if let Err(error) = result {
            log::error!("cannot color the code: {error}");
        }
    }

    pub(super) fn clear_colors(&self, editor: &mut Editor, cx: &mut Context<Editor>) {
        let none = DecorationSet::empty(editor.snapshot());
        editor.set_decorations(self.colors.layer, none, cx);
    }
}
