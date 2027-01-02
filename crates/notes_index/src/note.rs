use std::ops::Range;

use markdown::{ClockTime, Date, Reminder, Repeat};
use properties::PropertyMap;

/// What the index keeps of a note, or of a canvas, which only has links.
///
/// All texts are in one string, because a large vault has millions of them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Note {
    pub(crate) text: Box<str>,
    pub(crate) links: Box<[LinkData]>,
    pub(crate) headings: Box<[HeadingData]>,
    pub(crate) blocks: Box<[BlockData]>,
    pub(crate) tasks: Box<[TaskData]>,
    pub(crate) tags: Box<[Slice]>,
    pub(crate) aliases: Box<[Slice]>,
    pub(crate) mentions: Box<[Slice]>,
    pub(crate) properties: PropertyMap,
    pub(crate) excerpt: Slice,
}

/// A part of [`Note::text`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Slice {
    pub start: u32,
    pub end: u32,
}

/// Where something is in the source of the note, with the line counted from 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Position {
    pub line: u32,
    pub start: u32,
    pub end: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LinkData {
    pub syntax: LinkSyntax,
    pub is_embed: bool,
    pub property: Option<Slice>,
    pub target: Slice,
    pub subpath: Option<SubpathData>,
    pub alias: Option<Slice>,
    pub passage: Slice,
    pub position: Position,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SubpathData {
    Heading(Slice),
    Block(Slice),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct HeadingData {
    pub level: u8,
    pub text: Slice,
    pub position: Position,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BlockData {
    pub id: Slice,
    pub passage: Slice,
    pub position: Position,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TaskData {
    pub source: Slice,
    pub title: Slice,
    pub is_done: bool,
    pub schedule: Schedule,
    pub position: Position,
}

/// The dates in a task line.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Schedule {
    pub due: Option<Date>,
    pub time: Option<ClockTime>,
    pub reminder: Option<Reminder>,
    pub repeat: Option<Repeat>,
    pub done: Option<Date>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkSyntax {
    /// `[[target]]`.
    Wiki,
    /// `[text](target)`.
    Markdown,
    /// `[label]: target`.
    Definition,
    /// The file of a card in a canvas, by its whole path from the root of the vault.
    Card,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Subpath<'a> {
    Heading(&'a str),
    Block(&'a str),
}

/// A link to another file, whether that file exists or not.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link<'a> {
    pub syntax: LinkSyntax,
    pub is_embed: bool,
    /// The key of the property that has the link. Its range is then the one of the value.
    pub property: Option<&'a str>,
    /// The note name or path as the note has it, without escapes.
    pub target: &'a str,
    pub subpath: Option<Subpath<'a>>,
    /// The text to show instead of the target.
    pub alias: Option<&'a str>,
    /// The line of the link, or the part around the link when the line is long.
    pub passage: &'a str,
    /// Where the target is in the passage. `None` when it is written with escapes.
    pub mark: Option<Range<usize>>,
    /// In a canvas, the place of the card among the others.
    pub line: usize,
    /// In a canvas, all of the card in the file.
    pub range: Range<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Heading<'a> {
    pub level: u8,
    /// Inline markup stays in it.
    pub text: &'a str,
    pub line: usize,
    pub range: Range<usize>,
}

/// A block that has an id to link to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block<'a> {
    pub id: &'a str,
    /// The first line of the block.
    pub passage: &'a str,
    pub line: usize,
    pub range: Range<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Task<'a> {
    /// The whole line. [`Note::find_task`] finds it again after an edit.
    pub source: &'a str,
    /// The text without dates and block id.
    pub title: &'a str,
    pub is_done: bool,
    pub schedule: Schedule,
    pub line: usize,
    pub range: Range<usize>,
}

impl Slice {
    /// `range` is from the start of this part.
    pub fn part(self, range: Range<usize>) -> Self {
        Self {
            start: self.start + range.start as u32,
            end: self.start + range.end as u32,
        }
    }

    fn within(self, outer: Self) -> Option<Range<usize>> {
        (outer.start <= self.start && self.end <= outer.end)
            .then(|| (self.start - outer.start) as usize..(self.end - outer.start) as usize)
    }
}

impl Position {
    fn line(self) -> usize {
        self.line as usize
    }

    fn range(self) -> Range<usize> {
        self.start as usize..self.end as usize
    }
}

impl Note {
    pub(crate) fn slice(&self, slice: Slice) -> &str {
        &self.text[slice.start as usize..slice.end as usize]
    }

    /// Every link in source order, those in properties first.
    pub fn links(&self) -> impl ExactSizeIterator<Item = Link<'_>> {
        self.links.iter().map(|link| Link {
            syntax: link.syntax,
            is_embed: link.is_embed,
            property: link.property.map(|key| self.slice(key)),
            target: self.slice(link.target),
            subpath: link.subpath.map(|subpath| match subpath {
                SubpathData::Heading(text) => Subpath::Heading(self.slice(text)),
                SubpathData::Block(text) => Subpath::Block(self.slice(text)),
            }),
            alias: link.alias.map(|alias| self.slice(alias)),
            passage: self.slice(link.passage),
            mark: link.target.within(link.passage),
            line: link.position.line(),
            range: link.position.range(),
        })
    }

    pub fn headings(&self) -> impl ExactSizeIterator<Item = Heading<'_>> {
        self.headings.iter().map(|heading| Heading {
            level: heading.level,
            text: self.slice(heading.text),
            line: heading.position.line(),
            range: heading.position.range(),
        })
    }

    pub fn blocks(&self) -> impl ExactSizeIterator<Item = Block<'_>> {
        self.blocks.iter().map(|block| Block {
            id: self.slice(block.id),
            passage: self.slice(block.passage),
            line: block.position.line(),
            range: block.position.range(),
        })
    }

    pub fn tasks(&self) -> impl ExactSizeIterator<Item = Task<'_>> {
        self.tasks.iter().map(|task| Task {
            source: self.slice(task.source),
            title: self.slice(task.title),
            is_done: task.is_done,
            schedule: task.schedule,
            line: task.position.line(),
            range: task.position.range(),
        })
    }

    /// The distinct tags in lower case, without `#`: those of the frontmatter, then the body.
    pub fn tags(&self) -> impl ExactSizeIterator<Item = &str> {
        self.tags.iter().map(|tag| self.slice(*tag))
    }

    pub fn aliases(&self) -> impl ExactSizeIterator<Item = &str> {
        self.aliases.iter().map(|alias| self.slice(*alias))
    }

    /// The people in `@[[name]]`.
    pub fn mentions(&self) -> impl ExactSizeIterator<Item = &str> {
        self.mentions.iter().map(|name| self.slice(*name))
    }

    pub fn properties(&self) -> &PropertyMap {
        &self.properties
    }

    /// The first text of the note, short enough for a list.
    pub fn excerpt(&self) -> &str {
        self.slice(self.excerpt)
    }

    /// Finds the heading of `[[note#Heading]]`, or of `[[note#Heading#Subheading]]`.
    pub fn find_heading(&self, subpath: &str) -> Option<Heading<'_>> {
        let place = *self.heading_places(subpath)?.last()?;
        self.headings().nth(place)
    }

    /// The heading that each part of a subpath names, by its place among the headings.
    pub(crate) fn heading_places(&self, subpath: &str) -> Option<Vec<usize>> {
        let mut headings = self.headings().enumerate();
        let mut level = 0;
        let parts = subpath.split('#').filter(|part| !part.trim().is_empty());
        parts
            .map(|part| {
                let wanted = comparable_heading(part);
                let (place, heading) = headings.find(|(_, heading)| {
                    heading.level > level && comparable_heading(heading.text) == wanted
                })?;
                level = heading.level;
                Some(place)
            })
            .collect()
    }

    /// The headings around a heading and the heading itself, from the outermost.
    pub(crate) fn heading_parents(&self, place: Option<usize>) -> Vec<usize> {
        let mut level = u8::MAX;
        let before = self.headings.iter().enumerate();
        let before = before.take(place.map_or(0, |place| place + 1)).rev();
        let mut places: Vec<_> = before
            .filter(|(_, heading)| {
                let is_around = heading.level < level;
                if is_around {
                    level = heading.level;
                }
                is_around
            })
            .map(|(place, _)| place)
            .collect();
        places.reverse();
        places
    }

    /// The text for the headings at these places in a link, without what would end the link.
    pub(crate) fn heading_subpath(&self, places: &[usize]) -> String {
        let headings = places.iter().filter_map(|place| self.headings.get(*place));
        let parts: Vec<_> = headings
            .map(|heading| {
                let text = self
                    .slice(heading.text)
                    .replace(['#', '^', '|', '[', ']', '\\'], " ");
                text.split_whitespace().collect::<Vec<_>>().join(" ")
            })
            .collect();
        parts.join("#")
    }

    /// The heading above a line, which the outline marks as the current one.
    pub fn heading_at(&self, line: usize) -> Option<Heading<'_>> {
        self.headings()
            .take_while(|heading| heading.line <= line)
            .last()
    }

    pub fn find_block(&self, id: &str) -> Option<Block<'_>> {
        self.blocks()
            .find(|block| block.id.eq_ignore_ascii_case(id))
    }
}

/// Punctuation and case do not count when a link names a heading.
fn comparable_heading(text: &str) -> String {
    let words = text.split(|c: char| {
        c.is_whitespace() || c.is_ascii_punctuation() && !matches!(c, '\'' | '-' | '_')
    });
    let words: Vec<_> = words.filter(|word| !word.is_empty()).collect();
    words.join(" ").to_lowercase()
}
