//! TeX between `$$` in a diagram. What draws the diagram knows no formulas, so each one goes in as a
//! single character that is as wide as the formula, and its shapes come over that place at the end.

use std::{fmt::Write, ops::Range, sync::Arc};

use formula::{Allowance, Display, Formula, plain_font};
use usvg::{
    AlignmentBaseline, DominantBaseline, Group, Node, Options, Paint, Text, TextAnchor, TextSpan,
    Tree,
};

use crate::{Error, Font, first_line, sealed};

const MARK: &str = "$$";
/// The private characters of the last plane, which no font of icons uses.
const FIRST: u32 = 0x10_0000;
const MOST: usize = 1_000;
/// Between the middle of a line of text and its baseline, in ems.
const MIDDLE: f64 = 0.3;
/// A line that shows nothing, which makes room for a high formula. A space would not count as a line.
const EMPTY: char = '\u{10fff0}';
/// The lines of a flowchart may be this wide at least, in ems.
const NARROWEST: f64 = 7.;
/// Two of them stand in the text with the width of a formula, and do not show. What draws the picture
/// leaves out the space after the last letter of a text, so the first one has it.
const SPACER: &str = "0";

type Measure<'a> = &'a dyn Fn(&str, Font) -> Option<f64>;

/// The formulas of one diagram.
#[derive(Clone, Default)]
pub(crate) struct Formulas {
    drawn: Arc<[Formula]>,
    sources: Arc<[String]>,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Flowchart,
    Sequence,
}

impl Kind {
    /// The kinds in which Mermaid has formulas.
    fn of(source: &str) -> Option<Self> {
        source.lines().find_map(|line| {
            let word = line.split_whitespace().next()?;
            match word.trim_end_matches(';') {
                "graph" | "flowchart" | "flowchart-elk" => Some(Self::Flowchart),
                "sequenceDiagram" => Some(Self::Sequence),
                _ => None,
            }
        })
    }
}

fn number(letter: char) -> Option<usize> {
    let number = usize::try_from(u32::from(letter).checked_sub(FIRST)?).ok()?;
    (number < MOST).then_some(number)
}

fn letter(number: usize) -> Option<char> {
    let number = u32::try_from(number).ok().filter(|_| number < MOST)?;
    char::from_u32(FIRST + number)
}

impl Formulas {
    /// The text of a diagram with a character in place of each formula. `None` when it has none.
    pub fn take(
        source: &str,
        family: &str,
        measure: Measure,
    ) -> Result<Option<(String, Self)>, Error> {
        let Some(kind) = Kind::of(source).filter(|_| source.contains(MARK)) else {
            return Ok(None);
        };
        if source.contains(|letter| letter == EMPTY || number(letter).is_some()) {
            return Ok(None);
        }
        let allowance = Allowance::default();
        let mut formulas = Vec::new();
        let mut sources = Vec::new();
        let mut text = String::with_capacity(source.len());
        for line in source.split_inclusive('\n') {
            let first = formulas.len();
            let mut line = match line.trim_start().starts_with("%%") {
                true => line.to_owned(),
                false => take_from(line, &allowance, &mut formulas, &mut sources)?,
            };
            if formulas.len() > first {
                make_room(&mut line, kind, &formulas, |text| {
                    let of_formulas = text
                        .chars()
                        .filter_map(|letter| formulas.get(number(letter)?));
                    let words = text.replace(|letter| number(letter).is_some(), "");
                    let font = Font {
                        family,
                        size: 1.,
                        weight: "normal",
                    };
                    let words = measure(&words, font).unwrap_or(f64::INFINITY);
                    of_formulas.map(|formula| formula.width).sum::<f64>() + words
                });
            }
            text.push_str(&line);
        }
        let taken = Self {
            drawn: formulas.into(),
            sources: sources.into(),
        };
        Ok((!taken.drawn.is_empty()).then_some((text, taken)))
    }

    pub fn sources(&self) -> Arc<[String]> {
        self.sources.clone()
    }

    fn of(&self, letter: char) -> Option<&Formula> {
        self.drawn.get(number(letter)?)
    }

    pub fn measure(&self, text: &str, font: Font, measure: Measure) -> Option<f64> {
        let text = text.replace(EMPTY, "");
        let mut width = 0.;
        for part in text.split_inclusive(|letter| self.of(letter).is_some()) {
            let formula = part.chars().next_back().and_then(|last| self.of(last));
            let words = match formula {
                Some(formula) => {
                    width += formula.width * font.size;
                    part.trim_end_matches(|letter| self.of(letter).is_some())
                }
                None => part,
            };
            if !words.is_empty() {
                width += measure(words, font)?;
            }
        }
        Some(width)
    }

    /// Puts the formulas into a sealed picture. `corner` is where its area starts.
    pub fn place(
        &self,
        markup: &str,
        corner: (f64, f64),
        family: &str,
        measure: Measure,
    ) -> Result<String, Error> {
        let tree = Tree::from_str(markup, &with_a_font()).map_err(|_| Error::Failed)?;
        let mut shapes = String::new();
        let mut texts = Vec::new();
        find_texts(tree.root(), &mut texts);
        for text in texts {
            self.draw_in(text, family, measure, &mut shapes);
        }
        let (left, top) = corner;
        let spacer = Font {
            family,
            size: 16.,
            weight: "normal",
        };
        let spacer = measure(SPACER, spacer).filter(|width| *width > 0.);
        let spacer = spacer.ok_or(Error::Failed)? / 16.;
        let mut placed = sealed::with_text(markup, |letter| {
            if letter == EMPTY {
                return Some(String::new());
            }
            let more = self.of(letter)?.width - 2. * spacer;
            Some(format!(
                "<tspan visibility=\"hidden\"><tspan letter-spacing=\"{more:.3}em\">{SPACER}</tspan>\
                 {SPACER}</tspan>"
            ))
        });
        let end = placed.rfind("</svg>").ok_or(Error::Failed)?;
        placed.insert_str(
            end,
            &format!("<g transform=\"translate({left} {top})\">{shapes}</g>"),
        );
        Ok(placed)
    }

    fn draw_in(&self, text: &Text, family: &str, measure: Measure, shapes: &mut String) {
        let (mut x, mut y) = (0., 0.);
        let mut before = 0;
        for chunk in text.chunks() {
            let letters = chunk.text().chars().count();
            let sum = |list: &[f32]| -> f64 {
                let list = list.iter().skip(before).take(letters);
                list.map(|by| f64::from(*by)).sum()
            };
            x = chunk.x().map_or(x, f64::from) + sum(text.dx());
            y = chunk.y().map_or(y, f64::from) + sum(text.dy());
            before += letters;
            let width = |range: Range<usize>| {
                let parts = chunk.spans().iter().filter_map(|span| {
                    let (start, end) = (span.start().max(range.start), span.end().min(range.end));
                    let part = chunk.text().get(start..end)?;
                    self.measure(part, font_of(span, family), measure)
                });
                parts.sum::<f64>()
            };
            let all = width(0..chunk.text().len());
            let start = match chunk.anchor() {
                TextAnchor::Start => x,
                TextAnchor::Middle => x - all / 2.,
                TextAnchor::End => x - all,
            };
            for (place, letter) in chunk.text().char_indices() {
                let Some(formula) = self.of(letter) else {
                    continue;
                };
                let span = chunk.spans().iter();
                let span = span
                    .clone()
                    .find(|span| (span.start()..span.end()).contains(&place));
                let Some(span) = span else { continue };
                let size = f64::from(span.font_size().get());
                let to = text.abs_transform();
                let color = match span.fill().map(|fill| fill.paint()) {
                    Some(Paint::Color(color)) => *color,
                    _ => usvg::Color::black(),
                };
                let _ = write!(
                    shapes,
                    "<g transform=\"matrix({} {} {} {} {} {}) translate({:.2} {:.2}) \
                     scale({size})\" color=\"#{:02x}{:02x}{:02x}\">{}</g>",
                    to.sx,
                    to.ky,
                    to.kx,
                    to.sy,
                    to.tx,
                    to.ty,
                    start + width(0..place),
                    y + shift(span) * size,
                    color.red,
                    color.green,
                    color.blue,
                    formula.shapes()
                );
            }
        }
    }
}

/// Text without a font is not in the tree at all. Which one it is does not matter, because `measure`
/// tells the widths.
/// The words of a diagram, with the source of each formula where it was.
pub(crate) fn put_back(words: &str, sources: &[String]) -> String {
    let mut text = String::with_capacity(words.len());
    for letter in words.chars().filter(|letter| *letter != EMPTY) {
        match number(letter).and_then(|number| sources.get(number)) {
            Some(source) => text.push_str(source),
            None => text.push(letter),
        }
    }
    text
}

pub(crate) fn with_a_font() -> Options<'static> {
    let mut options = Options::default();
    if let Some(font) = plain_font() {
        options.fontdb_mut().load_font_data(font.into_owned());
    }
    options.font_resolver.select_font = Box::new(|_, fonts| fonts.faces().next().map(|it| it.id));
    options
}

fn font_of<'a>(span: &'a TextSpan, family: &'a str) -> Font<'a> {
    Font {
        family,
        size: span.font_size().get().into(),
        weight: if span.font().weight() >= 600 {
            "bold"
        } else {
            "normal"
        },
    }
}

/// How far the baseline is below the place of a text, in ems of a usual font.
fn shift(span: &TextSpan) -> f64 {
    let is_middle = match span.alignment_baseline() {
        AlignmentBaseline::Auto | AlignmentBaseline::Baseline => matches!(
            span.dominant_baseline(),
            DominantBaseline::Middle | DominantBaseline::Central
        ),
        AlignmentBaseline::Middle | AlignmentBaseline::Central => true,
        _ => false,
    };
    if is_middle { MIDDLE } else { 0. }
}

pub(crate) fn find_texts<'a>(group: &'a Group, found: &mut Vec<&'a Text>) {
    for node in group.children() {
        match node {
            Node::Group(group) => find_texts(group, found),
            Node::Text(text) => found.push(text),
            Node::Path(_) | Node::Image(_) => {}
        }
    }
}

fn take_from(
    line: &str,
    allowance: &Allowance,
    formulas: &mut Vec<Formula>,
    sources: &mut Vec<String>,
) -> Result<String, Error> {
    let mut text = String::new();
    let mut rest = line;
    while let Some((before, (source, after))) = rest
        .split_once(MARK)
        .and_then(|(before, rest)| Some((before, rest.split_once(MARK)?)))
    {
        let formula = allowance.draw(source, Display::Block).map_err(|error| {
            Error::Invalid(first_line(&format!("{MARK}{source}{MARK}: {error}")))
        })?;
        text.push_str(before);
        text.push(letter(formulas.len()).ok_or(Error::Failed)?);
        formulas.push(formula);
        sources.push(source.trim().to_owned());
        rest = after;
    }
    text.push_str(rest);
    Ok(text)
}

/// Puts empty lines around the formulas that are higher than a line of text.
fn make_room(line: &mut String, kind: Kind, formulas: &[Formula], width: impl Fn(&str) -> f64) {
    let room = |letter| {
        let formula = formulas.get(number(letter)?)?;
        let need = (formula.ascent - MIDDLE).max(formula.descent + MIDDLE);
        let lines = (need - 0.6).ceil().max(0.) as usize;
        (lines > 0).then_some(lines)
    };
    let surround = |text: &str, lines: usize| {
        let (above, below) = (format!("{EMPTY}<br/>"), format!("<br/>{EMPTY}"));
        format!("{}{text}{}", above.repeat(lines), below.repeat(lines))
    };
    let mut place = 0;
    while let Some((at, _)) = line[place..]
        .char_indices()
        .find(|(_, letter)| room(*letter).is_some())
    {
        let Some(label) = label(line, place + at, kind) else {
            return;
        };
        let text = line[label.clone()].trim();
        let fits = kind == Kind::Sequence || width(text) <= NARROWEST;
        let with_room = if fits {
            surround(
                text,
                text.chars().filter_map(room).max().unwrap_or_default(),
            )
        } else {
            // The words go on in a next line, which would be over the formula.
            let parts = text.split_inclusive(|letter| room(letter).is_some());
            let parts = parts.flat_map(|part| {
                let last = part.char_indices().next_back();
                let high = last.and_then(|(at, letter)| Some((at, room(letter)?)));
                let (words, high) = match high {
                    Some((at, lines)) => (&part[..at], Some(surround(&part[at..], lines))),
                    None => (part, None),
                };
                let words = Some(words.trim()).filter(|words| !words.is_empty());
                words.map(str::to_owned).into_iter().chain(high)
            });
            parts.collect::<Vec<_>>().join("<br/>")
        };
        place = label.start + with_room.len();
        line.replace_range(label, &with_room);
    }
}

/// The line of a label that has the character at `at`.
fn label(line: &str, at: usize, kind: Kind) -> Option<Range<usize>> {
    let (mut before, after) = line.split_at(at);
    let mut skipped = 0;
    let is_quoted = before.matches('"').count() % 2 == 1;
    let (opens, closes): (&[&str], &[&str]) = match kind {
        Kind::Flowchart if is_quoted => (&["\"", "`", "<br>", "<br/>"], &["\"", "`", "<br"]),
        Kind::Flowchart => (
            &["[", "(", "{", "|", "<br>", "<br/>"],
            &["]", ")", "}", "|", "<br"],
        ),
        Kind::Sequence => {
            let is_text = ["->", "-)", "-x", "Note ", "note ", " as "];
            if !is_text.iter().any(|part| before.contains(part)) {
                return None;
            }
            let start = before.find(':').map(|colon| colon + 1);
            skipped = start.or_else(|| Some(before.find(" as ")? + 4))?;
            before = &before[skipped..];
            (&["", "<br>", "<br/>"], &["<br", "\r", "\n"])
        }
    };
    let start = opens.iter().filter_map(|open| match open.is_empty() {
        true => Some(skipped),
        false => Some(skipped + before.rfind(open)? + open.len()),
    });
    let end = closes.iter().filter_map(|close| after.find(close));
    let end = end.min().unwrap_or(after.trim_end().len());
    Some(start.max()?..at + end)
}
