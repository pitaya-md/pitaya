//! The texts that plugins show in place of others in a note, such as an arrow for `->`, and those
//! that they give another look.
//!
//! The plugin finds them, so they come a moment after an edit. Those of the text before stay until
//! then and move with it.

use std::{
    collections::{HashMap, HashSet},
    iter,
    ops::Range,
    sync::Arc,
    time::Duration,
};

use css::{ColorScheme, Stylesheet};
use editor::{Decoration, DecorationSet, Editor, Snapshot, Widget};
use futures::future::join_all;
use gpui::{
    App, AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement, SharedString,
    Styled, Subscription, Task, Window, div, px, size,
};
use markdown::{Block, Document, Inline, InlineKind, Piece};
use plugin_host::{ShownAs, TextReplacement, TextRun, TextSurface};
use theme::{TextLook, Theme};
use ui::ThemeContext;
use workspace::{OpenVault, ShownNote};

use crate::{
    marks::{Classes, Looks, mark_style},
    plugins::{Plugins, TextWriter},
    rewrites::{Rewrite, is_plain, rewrites},
    run_widget::run_widget,
};

/// How much text a plugin gets at once, so that one call does not take it long.
const BATCH: usize = 64 * 1024;

/// A longer text is left out, and the note shows what it has.
const LONGEST_TEXT: usize = 200;

const LONGEST_CLASS_NAME: usize = 200;

/// How long the texts of one plugin wait for those of the others, so that all change together.
const PATIENCE: Duration = Duration::from_millis(100);

pub(crate) struct PluginTexts {
    note: ShownNote,
    surface: TextSurface,
    plugins: Entity<Plugins>,
    writers: Vec<Writer>,
    /// Runs while some plugins have answered and others have not.
    waiting: Option<Task<()>>,
    /// Whether a plugin took too long, so that nobody waits for it.
    is_late: bool,
    shows_any: bool,
    /// In the theme that shows, once a class is used.
    looks: Option<Looks>,
    _subscriptions: [Subscription; 4],
}

/// A plugin that shows other texts.
struct Writer {
    plugin: TextWriter,
    /// What shows in each text of the note.
    known: HashMap<Arc<str>, Vec<Shown>>,
    asking: Option<Task<()>>,
}

#[derive(Clone, Debug, PartialEq)]
enum Part {
    Text(SharedString),
    Classes(Classes),
    Runs(Vec<Run>),
}

#[derive(Clone, Debug, PartialEq)]
struct Run {
    text: SharedString,
    classes: Option<Classes>,
    href: Option<SharedString>,
    is_code: bool,
}

/// How a part of a note shows in an exported file.
#[derive(Clone, Debug, PartialEq)]
pub enum ShownPart {
    /// Another text in its place.
    Text(SharedString),
    Look(TextLook),
    /// These runs in its place, one after the other.
    Runs(Vec<ShownRun>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct ShownRun {
    pub text: SharedString,
    pub look: TextLook,
    pub href: Option<SharedString>,
    pub is_code: bool,
}

#[derive(Clone, Debug, PartialEq)]
struct Shown {
    range: Range<usize>,
    part: Part,
    priority: f64,
}

impl PluginTexts {
    pub(crate) fn attach(note: ShownNote, _: &mut Window, cx: &mut App) -> Entity<Self> {
        let plugins = Plugins::of(&note.vault, cx);
        let editor = note.preview.read(cx).editor().clone();
        cx.new(|cx| {
            let subscriptions = [
                cx.observe(&editor, |this: &mut Self, editor, cx| {
                    if surface(&editor, cx) != this.surface {
                        this.follow(cx);
                    }
                }),
                cx.observe(&note.preview, |this: &mut Self, _, cx| this.follow(cx)),
                cx.observe(&plugins, |this, _, cx| this.follow(cx)),
                ui::observe_theme(cx, |this: &mut Self, cx| {
                    this.looks = None;
                    this.follow(cx);
                }),
            ];
            let mut this = Self {
                note,
                surface: surface(&editor, cx),
                plugins,
                writers: Vec::new(),
                waiting: None,
                is_late: false,
                shows_any: false,
                looks: None,
                _subscriptions: subscriptions,
            };
            this.follow(cx);
            this
        })
    }

    fn follow_writers(&mut self, cx: &App) {
        let mut before = std::mem::take(&mut self.writers);
        let now = self.plugins.read(cx).text_writers().into_iter();
        let now = now.map(|plugin| {
            let same = before
                .iter()
                .position(|writer| writer.plugin.rules == plugin.rules);
            same.map_or_else(
                || Writer {
                    plugin,
                    known: HashMap::new(),
                    asking: None,
                },
                |index| before.swap_remove(index),
            )
        });
        self.writers = now.collect();
        let surface = surface(self.note.preview.read(cx).editor(), cx);
        if surface != self.surface {
            self.surface = surface;
            for writer in &mut self.writers {
                writer.known.clear();
                writer.asking = None;
            }
        }
    }

    fn follow(&mut self, cx: &mut Context<Self>) {
        self.follow_writers(cx);
        if self.writers.is_empty() && !self.shows_any {
            return;
        }
        let Some((document, note)) = self.note.preview.read(cx).current_document(cx) else {
            return;
        };
        if self.writers.is_empty() {
            return self.show(&note, &[], cx);
        }
        let texts = texts(document, |range| note.slice(range).into());
        let surface = self.surface;
        for writer in &mut self.writers {
            writer.follow(&texts, surface, cx);
        }
        let behind = self.writers.iter().filter(|writer| writer.asking.is_some());
        let behind = behind.count();
        if behind == 0 {
            self.waiting = None;
            self.is_late = false;
        } else if !self.is_late {
            if behind < self.writers.len() && self.waiting.is_none() {
                self.wait(cx);
            }
            return;
        }
        self.show(&note, &texts, cx);
    }

    fn wait(&mut self, cx: &mut Context<Self>) {
        let patience = cx.background_executor().timer(PATIENCE);
        self.waiting = Some(cx.spawn(async move |this, cx| {
            patience.await;
            this.update(cx, |this, cx| {
                this.is_late = true;
                this.follow(cx);
            })
            .ok();
        }));
    }

    fn show(&mut self, note: &Snapshot, texts: &[(Arc<str>, usize)], cx: &mut Context<Self>) {
        let mut places = HashMap::new();
        let mut decorations = Vec::new();
        for (text, start) in texts {
            let known = self
                .writers
                .iter()
                .filter_map(|writer| writer.known.get(text));
            for Shown { range, part, .. } in without_overlaps(known.flatten().cloned().collect()) {
                let range = start + range.start..start + range.end;
                match part {
                    Part::Text(text) => {
                        let place = places.entry(text.clone()).or_insert(0_usize);
                        *place += 1;
                        let decoration = Decoration::replace(range.clone(), widget(*place, &text));
                        decorations.push(decoration.revealed_by(range));
                    }
                    Part::Classes(classes) => {
                        let looks = &mut self.looks;
                        let looks = looks.get_or_insert_with(|| Looks::new(cx.theme().source()));
                        let look = looks.get(&classes);
                        if *look != TextLook::default() {
                            decorations.push(Decoration::mark(range, mark_style(look)));
                        }
                    }
                    Part::Runs(runs) => {
                        let looks = &mut self.looks;
                        let looks = looks.get_or_insert_with(|| Looks::new(cx.theme().source()));
                        let runs: Vec<_> = runs.iter().map(|run| drawn(run, looks)).collect();
                        let text: String = runs.iter().map(|run| run.text.as_ref()).collect();
                        let text = SharedString::from(text);
                        let place = places.entry(text.clone()).or_insert(0_usize);
                        *place += 1;
                        let preview = self.note.preview.downgrade();
                        let widget = run_widget(*place, &text, runs, preview);
                        let decoration = Decoration::replace(range.clone(), widget);
                        decorations.push(decoration.revealed_by(range));
                    }
                }
            }
        }
        self.shows_any = !decorations.is_empty();
        match DecorationSet::new(note, decorations) {
            Ok(decorations) => {
                let editor = self.note.preview.read(cx).editor().clone();
                editor.update(cx, |editor, cx| {
                    editor.set_decorations(self.note.layer, decorations, cx);
                });
            }
            Err(error) => log::error!("the texts of plugins cannot show: {error}"),
        }
    }
}

impl Writer {
    /// Asks the plugin about the texts that are new, unless it has not answered yet.
    fn follow(
        &mut self,
        texts: &[(Arc<str>, usize)],
        surface: TextSurface,
        cx: &mut Context<PluginTexts>,
    ) {
        if self.asking.is_some() {
            return;
        }
        let missing = texts.iter().map(|(text, _)| text);
        let missing: HashSet<_> = missing
            .filter(|text| !self.known.contains_key(*text))
            .cloned()
            .collect();
        if missing.is_empty() {
            if self.known.len() > texts.len() {
                let used: HashSet<_> = texts.iter().map(|(text, _)| text).collect();
                self.known.retain(|text, _| used.contains(text));
            }
            return;
        }
        let (rules, plugin) = (self.plugin.rules, self.plugin.clone());
        let asked = cx.background_spawn(ask(plugin, missing, surface));
        self.asking = Some(cx.spawn(async move |this, cx| {
            let known = asked.await;
            this.update(cx, |this, cx| {
                let mut writers = this.writers.iter_mut();
                if let Some(writer) = writers.find(|writer| writer.plugin.rules == rules) {
                    writer.known.extend(known);
                    writer.asking = None;
                }
                this.follow(cx);
            })
            .ok();
        }));
    }
}

/// What the plugins show in place of parts of a note and how others look, in order. They have the
/// looks of the light theme, as every exported note. A plugin that fails shows nothing.
pub fn shown_texts(
    vault: &Entity<OpenVault>,
    note: Arc<str>,
    cx: &mut App,
) -> Task<Vec<(Range<usize>, ShownPart)>> {
    let writers = Plugins::of(vault, cx).read(cx).text_writers();
    if writers.is_empty() {
        return Task::ready(Vec::new());
    }
    cx.background_spawn(async move {
        let document = match Document::parse(&note) {
            Ok(document) => document,
            Err(error) => {
                log::warn!("no plugin reads a note that is not Markdown: {error}");
                return Vec::new();
            }
        };
        let texts = texts(&document, |range| note[range].into());
        let distinct: HashSet<_> = texts.iter().map(|(text, _)| text.clone()).collect();
        let writers = writers.into_iter();
        let known =
            join_all(writers.map(|plugin| ask(plugin, distinct.clone(), TextSurface::Export)))
                .await;
        let shown = texts.iter().flat_map(|(text, start)| {
            let known = known.iter().filter_map(|known| known.get(text));
            let shown = without_overlaps(known.flatten().cloned().collect());
            shown.into_iter().map(move |Shown { range, part, .. }| {
                (start + range.start..start + range.end, part)
            })
        });
        let mut looks = Looks::new(Theme::builtin(ColorScheme::Light));
        let parts = shown.map(|(range, part)| {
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
    })
}

async fn ask(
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

fn surface(editor: &Entity<Editor>, cx: &App) -> TextSurface {
    match editor.read(cx).is_reading() {
        true => TextSurface::ReadingView,
        false => TextSurface::LivePreview,
    }
}

fn drawn(run: &Run, looks: &mut Looks) -> ShownRun {
    let classes = run.classes.as_ref();
    ShownRun {
        text: run.text.clone(),
        look: classes.map_or_else(TextLook::default, |classes| looks.get(classes).clone()),
        href: run.href.clone(),
        is_code: run.is_code,
    }
}

/// `place` counts the places in the note that show this text.
fn widget(place: usize, text: &SharedString) -> Widget {
    let key = SharedString::from(format!("plugin-text-{place}-{text}"));
    let width = text.chars().count() as f32 * 8.;
    let text = text.clone();
    let name = key.clone();
    let widget = Widget::new(key, move |_, _, _| {
        let selector = name.clone();
        div()
            .debug_selector(move || selector.into())
            .whitespace_nowrap()
            .child(text.clone())
            .into_any_element()
    });
    widget.estimated_size(size(px(width), px(20.)))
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
fn texts(document: &Document, slice: impl Fn(Range<usize>) -> Arc<str>) -> Vec<(Arc<str>, usize)> {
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
