use std::{
    collections::{HashMap, HashSet},
    iter,
    ops::Range,
    sync::Arc,
};

use css::{ColorScheme, Stylesheet};
use futures::future::join_all;
use markdown::{Block, Document, Inline, InlineKind, Piece};
use plugin_host::{Plugin, ShownAs, TextReplacement, TextRun, TextSurface};
use theme::{TextLook, Theme};

use crate::{
    looks::{Classes, Looks},
    rewrites::{Rewrite, is_plain, rewrites},
};

/// How much text a plugin gets at once, so that one call does not take it long.
const BATCH: usize = 64 * 1024;

/// A longer text is left out, and the note shows what it has.
const LONGEST_TEXT: usize = 200;

const LONGEST_CLASS_NAME: usize = 200;

/// A plugin that shows other texts.
#[derive(Clone)]
pub struct TextWriter {
    /// Names the rules that it has now.
    pub rules: u32,
    pub plugin: Arc<Plugin>,
    pub styles: Option<Arc<Stylesheet>>,
}

/// What shows in place of a text, or how it looks.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Part {
    Text(Arc<str>),
    Classes(Classes),
    Runs(Vec<Run>),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Run {
    pub text: Arc<str>,
    pub classes: Option<Classes>,
    pub href: Option<Arc<str>>,
    pub is_code: bool,
}

/// What is drawn for a [`Part`] in one theme.
#[derive(Clone, Debug, PartialEq)]
pub enum ShownPart {
    /// Another text in its place.
    Text(Arc<str>),
    Look(TextLook),
    /// These runs in its place, one after the other.
    Runs(Vec<ShownRun>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct ShownRun {
    pub text: Arc<str>,
    pub look: TextLook,
    pub href: Option<Arc<str>>,
    pub is_code: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    pub range: Range<usize>,
    pub part: Part,
    priority: f64,
}

impl From<ShownPart> for export::Shown {
    fn from(part: ShownPart) -> Self {
        match part {
            ShownPart::Text(text) => Self::Text(text.to_string()),
            ShownPart::Look(look) => Self::Look(look),
            ShownPart::Runs(runs) => Self::Runs(runs.into_iter().map(Into::into).collect()),
        }
    }
}

impl From<ShownRun> for export::Run {
    fn from(run: ShownRun) -> Self {
        Self {
            text: run.text.to_string(),
            look: run.look,
            href: run.href.map(|href| href.to_string()),
            is_code: run.is_code,
        }
    }
}

/// What the plugins show in place of parts of a note and how others look, in order. They have the
/// looks of the light theme, as every exported note. A plugin that fails shows nothing.
pub async fn shown_texts(
    writers: Vec<TextWriter>,
    note: Arc<str>,
) -> Vec<(Range<usize>, ShownPart)> {
    if writers.is_empty() {
        return Vec::new();
    }
    let document = match Document::parse(&note) {
        Ok(document) => document,
        Err(error) => {
            log::warn!("no plugin reads a note that is not Markdown: {error}");
            return Vec::new();
        }
    };
    let texts = texts(&document, |range| note[range].into());
    let distinct: HashSet<_> = texts.iter().map(|(text, _)| text.clone()).collect();
    let asked = writers
        .into_iter()
        .map(|writer| ask(writer, distinct.clone(), TextSurface::Export));
    let known = join_all(asked).await;
    let mut looks = Looks::new(Theme::builtin(ColorScheme::Light));
    let parts = shown_in(&texts, &known).into_iter().map(|(range, part)| {
        let part = match part {
            Part::Text(text) => ShownPart::Text(text),
            Part::Classes(classes) => ShownPart::Look(looks.get(&classes).clone()),
            Part::Runs(runs) => {
                ShownPart::Runs(runs.iter().map(|run| drawn(run, &mut looks)).collect())
            }
        };
        (range, part)
    });
    parts.collect()
}

/// Where the plugins show something else in a note. `known` has what each of them answered about its
/// texts.
pub fn shown_in<'a>(
    texts: &[(Arc<str>, usize)],
    known: impl IntoIterator<Item = &'a HashMap<Arc<str>, Vec<Shown>>> + Clone,
) -> Vec<(Range<usize>, Part)> {
    let parts = texts.iter().flat_map(|(text, start)| {
        let known = known.clone().into_iter();
        let known = known.filter_map(|known| known.get(text));
        let shown = without_overlaps(known.flatten().cloned().collect());
        shown
            .into_iter()
            .map(move |Shown { range, part, .. }| (start + range.start..start + range.end, part))
    });
    parts.collect()
}

/// What a plugin shows in each of these texts. Nothing when it fails.
pub async fn ask(
    writer: TextWriter,
    texts: HashSet<Arc<str>>,
    surface: TextSurface,
) -> HashMap<Arc<str>, Vec<Shown>> {
    let TextWriter { plugin, styles, .. } = writer;
    let mut known = HashMap::new();
    for batch in batches(texts) {
        let texts: Vec<&str> = batch.iter().map(AsRef::as_ref).collect();
        let answer = plugin.replace_texts(&texts, surface).wait().await;
        let answer = answer.unwrap_or_else(|error| {
            log::warn!("{} did not read a note: {error}", plugin.id());
            Vec::new()
        });
        let answer = answer.into_iter().chain(iter::repeat_with(Vec::new));
        known.extend(batch.into_iter().zip(answer).map(|(text, replacements)| {
            let shown = shown(&text, replacements, styles.as_ref());
            (text, shown)
        }));
    }
    known
}

pub fn drawn(run: &Run, looks: &mut Looks) -> ShownRun {
    let classes = run.classes.as_ref();
    ShownRun {
        text: run.text.clone(),
        look: classes.map_or_else(TextLook::default, |classes| looks.get(classes).clone()),
        href: run.href.clone(),
        is_code: run.is_code,
    }
}

fn batches(texts: HashSet<Arc<str>>) -> Vec<Vec<Arc<str>>> {
    let mut batches = Vec::new();
    let mut batch = Vec::new();
    let mut length = 0;
    for text in texts {
        if length > 0 && length + text.len() > BATCH {
            batches.push(std::mem::take(&mut batch));
            length = 0;
        }
        length += text.len();
        batch.push(text);
    }
    batches.push(batch);
    batches
}

/// What a plugin shows in a text, with places in bytes. What makes no sense is left out.
fn shown(
    text: &str,
    mut replacements: Vec<TextReplacement>,
    styles: Option<&Arc<Stylesheet>>,
) -> Vec<Shown> {
    replacements.retain(|replacement| replacement.from < replacement.to);
    let mut places: Vec<_> = replacements
        .iter()
        .flat_map(|it| [it.from, it.to])
        .collect();
    places.sort_unstable();
    places.dedup();
    let mut offsets = Offsets::new(text);
    let offsets: HashMap<_, _> = places
        .into_iter()
        .filter_map(|place| Some((place, offsets.of(place)?)))
        .collect();
    let mut shown = Vec::new();
    for TextReplacement {
        from,
        to,
        shown: shown_as,
        priority,
    } in replacements
    {
        let (Some(from), Some(to)) = (offsets.get(&from), offsets.get(&to)) else {
            continue;
        };
        let mut add = |range, part: Option<Part>| {
            shown.extend(part.map(|part| Shown {
                range,
                part,
                priority,
            }));
        };
        match shown_as {
            ShownAs::Text(text) => {
                let is_short = is_short(&text);
                add(*from..*to, is_short.then(|| Part::Text(text.into())));
            }
            ShownAs::ClassName(names) => {
                add(*from..*to, classes(names, styles).map(Part::Classes));
            }
            ShownAs::Runs(runs) => {
                for (range, rewrite) in rewrites(&text[*from..*to], &runs) {
                    let part = match rewrite {
                        Rewrite::ClassName(names) => classes(names, styles).map(Part::Classes),
                        Rewrite::Runs(runs) => part_of(runs, styles),
                    };
                    add(from + range.start..from + range.end, part);
                }
            }
        }
    }
    without_overlaps(shown)
}

fn is_short(text: &str) -> bool {
    text.chars().nth(LONGEST_TEXT).is_none()
}

fn classes(names: String, styles: Option<&Arc<Stylesheet>>) -> Option<Classes> {
    let styles = styles.filter(|_| names.len() <= LONGEST_CLASS_NAME)?;
    Some(Classes {
        names: names.into(),
        styles: styles.clone(),
    })
}

fn part_of(runs: Vec<TextRun>, styles: Option<&Arc<Stylesheet>>) -> Option<Part> {
    let text: String = runs.iter().map(|run| run.text.as_str()).collect();
    if !is_short(&text) {
        return None;
    }
    if runs.iter().all(is_plain) {
        return Some(Part::Text(text.into()));
    }
    let runs: Vec<_> = runs
        .into_iter()
        .map(|run| Run {
            text: run.text.into(),
            classes: run.class_name.and_then(|names| classes(names, styles)),
            href: run.href.map(Into::into),
            is_code: run.is_code,
        })
        .collect();
    Some(Part::Runs(runs))
}

/// Of two that overlap the one that starts first stays, and of two that start together the one with
/// the higher priority.
fn without_overlaps(mut shown: Vec<Shown>) -> Vec<Shown> {
    shown.sort_by(|one, other| {
        let priority = other.priority.total_cmp(&one.priority);
        one.range.start.cmp(&other.range.start).then(priority)
    });
    let mut end = 0;
    shown.retain(|shown| {
        let is_free = shown.range.start >= end;
        if is_free {
            end = shown.range.end;
        }
        is_free
    });
    shown
}

/// Turns offsets in UTF-16 code units into those in bytes. Each has to be after the one before.
struct Offsets<'a> {
    rest: &'a str,
    utf16: usize,
    utf8: usize,
}

impl<'a> Offsets<'a> {
    fn new(text: &'a str) -> Self {
        Self {
            rest: text,
            utf16: 0,
            utf8: 0,
        }
    }

    /// `None` for one inside of a character or after the text.
    fn of(&mut self, utf16: usize) -> Option<usize> {
        while self.utf16 < utf16 {
            let mut characters = self.rest.chars();
            let next = characters.next()?;
            self.rest = characters.as_str();
            self.utf16 += next.len_utf16();
            self.utf8 += next.len_utf8();
        }
        (self.utf16 == utf16).then_some(self.utf8)
    }
}

/// The plain texts of a note and where they are: no code, formulas, addresses or tags.
pub fn texts(
    document: &Document,
    slice: impl Fn(Range<usize>) -> Arc<str>,
) -> Vec<(Arc<str>, usize)> {
    let mut ranges = Vec::new();
    for piece in document.pieces_in(0..document.len()) {
        for block in piece.blocks() {
            texts_of_block(piece, block, &mut ranges);
        }
    }
    let texts = ranges.into_iter();
    texts
        .map(|range| (slice(range.clone()), range.start))
        .collect()
}

fn texts_of_block(piece: Piece, block: &Block, ranges: &mut Vec<Range<usize>>) {
    texts_in(piece, block.inlines(), ranges);
    for child in piece.children(block) {
        texts_of_block(piece, child, ranges);
    }
}

fn texts_in<'a>(
    piece: Piece,
    inlines: impl IntoIterator<Item = &'a Inline>,
    ranges: &mut Vec<Range<usize>>,
) {
    let mut follows_text = false;
    for inline in inlines {
        let is_text = matches!(inline.kind, InlineKind::Text);
        if is_text {
            let range = piece.resolve(inline.span);
            match ranges.last_mut() {
                Some(last) if follows_text && last.end == range.start => last.end = range.end,
                _ => ranges.push(range),
            }
        } else if !matches!(inline.kind, InlineKind::Image(_)) {
            texts_in(piece, inline.kind.children(), ranges);
        }
        follows_text = is_text;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_plugin_shows_is_short_and_between_characters() {
        let replacement = |from, to, text: &str, priority| TextReplacement {
            from,
            to,
            shown: ShownAs::Text(text.to_owned()),
            priority,
        };
        let replacements = vec![
            replacement(5, 7, "late", 9.),
            replacement(3, 6, "low", 0.),
            replacement(3, 5, "high", 1.),
            replacement(1, 2, "half", 0.),
            replacement(7, 99, "outside", 0.),
            replacement(2, 3, &"long".repeat(LONGEST_TEXT), 0.),
        ];
        let expected = |range, text: &str, priority| Shown {
            range,
            part: Part::Text(text.to_owned().into()),
            priority,
        };
        assert_eq!(
            shown("🍍 é->x", replacements, None),
            [expected(5..8, "high", 1.), expected(8..10, "late", 9.)]
        );
    }
}
