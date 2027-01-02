//! Writes text with its formatting as Markdown.

use std::fmt::Write as _;

/// The formatting of a piece of text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Style {
    pub underline: bool,
    pub highlight: bool,
    pub strike: bool,
    pub strong: bool,
    pub emphasis: bool,
}

impl Style {
    fn marks(self) -> impl Iterator<Item = Mark> {
        let marks = [
            (self.underline, Mark::Underline),
            (self.highlight, Mark::Highlight),
            (self.strike, Mark::Strike),
            (self.strong, Mark::Strong),
            (self.emphasis, Mark::Emphasis),
        ];
        marks
            .into_iter()
            .filter(|(is_on, _)| *is_on)
            .map(|(_, mark)| mark)
    }

    fn has(self, mark: Mark) -> bool {
        self.marks().any(|own| own == mark)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mark {
    Underline,
    Highlight,
    Strike,
    Strong,
    Emphasis,
}

impl Mark {
    fn start(self) -> &'static str {
        match self {
            Self::Underline => "<u>",
            Self::Highlight => "==",
            Self::Strike => "~~",
            Self::Strong => "**",
            Self::Emphasis => "*",
        }
    }

    fn end(self) -> &'static str {
        match self {
            Self::Underline => "</u>",
            mark => mark.start(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Piece {
    /// Text as the person wrote it.
    Text(String),
    /// Markdown that is ready, such as a link.
    Ready(String),
    Break,
}

/// Where a line of Markdown goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// Each line break is one.
    Paragraph,
    /// There is only one line.
    Line,
    /// There is only one line, and `|` ends it.
    Cell,
}

/// A line of text, piece by piece.
#[derive(Clone, Debug, Default)]
pub struct Line(Vec<(Style, Piece)>);

impl Line {
    /// Adds text of a page. Notion shows each line of it as one.
    pub fn text(&mut self, style: Style, text: &str) {
        for (index, line) in text.split('\n').enumerate() {
            if index > 0 {
                self.push(style, Piece::Break);
            }
            if !line.is_empty() {
                self.push(style, Piece::Text(line.replace('\r', "")));
            }
        }
    }

    pub fn push(&mut self, style: Style, piece: Piece) {
        if let (Some((known, Piece::Text(before))), Piece::Text(text)) = (self.0.last_mut(), &piece)
            && *known == style
        {
            before.push_str(text);
            return;
        }
        self.0.push((style, piece));
    }

    pub fn append(&mut self, other: Self) {
        for (style, piece) in other.0 {
            self.push(style, piece);
        }
    }

    /// Notion adds a line break before formatted text that follows one in the same block. It comes
    /// after a space or after the real break.
    pub fn drop_added_break(&mut self) {
        let before = self.0.len().checked_sub(2).map(|index| &self.0[index].1);
        let is_added = match before {
            Some(Piece::Break) => true,
            Some(Piece::Text(text)) => text.ends_with(' '),
            _ => false,
        };
        if is_added && matches!(self.0.last(), Some((_, Piece::Break))) {
            self.0.pop();
        }
    }

    pub fn is_blank(&self) -> bool {
        self.0.iter().all(|(_, piece)| match piece {
            Piece::Text(text) => text.trim().is_empty(),
            Piece::Ready(text) => text.is_empty(),
            Piece::Break => true,
        })
    }

    pub fn markdown(&self, place: Place) -> String {
        let mut writer = Writer {
            out: String::new(),
            open: Vec::new(),
            waiting: String::new(),
            breaks: 0,
            place,
        };
        for (index, (style, piece)) in self.0.iter().enumerate() {
            match piece {
                Piece::Break => writer.line_break(),
                Piece::Ready(text) if text.is_empty() => {}
                Piece::Ready(text) => {
                    writer.open(&self.0[index..], *style);
                    match place {
                        Place::Cell => writer.out.push_str(&text.replace('|', "\\|")),
                        _ => writer.out.push_str(text),
                    }
                }
                Piece::Text(text) => {
                    let inner = text.trim_start();
                    writer.waiting.push_str(&text[..text.len() - inner.len()]);
                    let inner = inner.trim_end();
                    if !inner.is_empty() {
                        writer.open(&self.0[index..], *style);
                        escape(inner, place, &mut writer.out);
                        let end = text.trim_end().len();
                        writer.waiting.push_str(&text[end..]);
                    }
                }
            }
        }
        writer.close_all();
        writer.out
    }
}

struct Writer {
    out: String,
    open: Vec<Mark>,
    /// Spaces that go before the next text, outside of the formatting that ends or starts there.
    waiting: String,
    breaks: usize,
    place: Place,
}

impl Writer {
    fn line_break(&mut self) {
        self.close_all();
        self.waiting.clear();
        self.breaks += 1;
    }

    fn close_all(&mut self) {
        for mark in self.open.drain(..).rev() {
            self.out.push_str(mark.end());
        }
    }

    /// Gets ready to write something in `style`, which `rest` begins with.
    fn open(&mut self, rest: &[(Style, Piece)], style: Style) {
        let keep = self
            .open
            .iter()
            .take_while(|mark| style.has(**mark))
            .count();
        for mark in self.open.drain(keep..).rev() {
            self.out.push_str(mark.end());
        }
        let breaks = std::mem::take(&mut self.breaks);
        if self.out.is_empty() {
            self.waiting.clear();
        } else if breaks > 0 {
            self.waiting.clear();
            match self.place {
                // More than one empty line is as good as one.
                Place::Paragraph => self.out.push_str(&"\n".repeat(breaks.min(2))),
                Place::Line => self.out.push(' '),
                Place::Cell => self.out.push_str("<br>"),
            }
        }
        self.out.push_str(&std::mem::take(&mut self.waiting));
        // What lasts longest goes outside, so that the marks do not cross.
        let mut new: Vec<_> = style
            .marks()
            .filter(|mark| !self.open.contains(mark))
            .collect();
        new.sort_by_key(|mark| {
            let lasts = rest
                .iter()
                .take_while(|(style, piece)| !matches!(piece, Piece::Break) && style.has(*mark));
            std::cmp::Reverse(lasts.count())
        });
        for mark in new {
            self.out.push_str(mark.start());
            self.open.push(mark);
        }
    }
}

/// Adds `text` so that Markdown shows it as it is. What could never be formatting stays plain.
fn escape(text: &str, place: Place, out: &mut String) {
    let is_line_start = place == Place::Paragraph && (out.is_empty() || out.ends_with('\n'));
    let done = if is_line_start {
        escape_start(text, out)
    } else {
        0
    };
    let bytes = text.as_bytes();
    let mut start = done;
    for (index, character) in text.char_indices().skip_while(|(index, _)| *index < done) {
        if !character.is_ascii_punctuation() {
            continue;
        }
        let before = match index {
            0 => out.chars().next_back(),
            index => text[..index].chars().next_back(),
        };
        let rest = &text[index + 1..];
        let after = rest.chars().next();
        let is_space = |side: Option<char>| side.is_none_or(char::is_whitespace);
        let is_word = |side: Option<char>| side.is_some_and(char::is_alphanumeric);
        // The next piece goes on right after this one, so its end counts as anything.
        let is_alone = is_space(before) && after.is_some_and(char::is_whitespace);
        let is_double = after == Some(character) || (index > 0 && bytes[index - 1] == bytes[index]);
        let needs_escape = match character {
            '`' => true,
            '*' => !is_alone,
            '_' => !is_alone && !(is_word(before) && is_word(after)),
            '~' | '=' | '%' => is_double && !is_alone,
            '\\' => after.is_none_or(|after| after.is_ascii_punctuation()),
            '<' => after.is_none_or(|after| after.is_ascii_alphabetic() || "/!?".contains(after)),
            '&' => rest
                .split_once(';')
                .is_some_and(|(name, _)| name.len() < 32 && !name.contains(char::is_whitespace)),
            '$' => after.is_none_or(|after| !after.is_whitespace() && !after.is_ascii_digit()),
            '#' => {
                let starts_tag = after.is_none_or(|after| after.is_alphabetic() || after == '_');
                starts_tag && !is_word(before)
            }
            '^' => is_space(before) && is_word(after),
            '[' => is_link(rest),
            '|' => place == Place::Cell,
            _ => false,
        };
        if needs_escape {
            out.push_str(&text[start..index]);
            out.push('\\');
            start = index;
        }
    }
    out.push_str(&text[start..]);
}

/// Whether a bracket before `rest` can begin a link, a footnote or an embed.
fn is_link(rest: &str) -> bool {
    if rest.starts_with(['[', '^']) {
        return true;
    }
    match rest.split_once(']') {
        Some((_, after)) => after.is_empty() || after.starts_with(['(', '[', ':']),
        None => true,
    }
}

/// Escapes what makes a block of a line that begins with `text`, and returns how much of it is done.
fn escape_start(text: &str, out: &mut String) -> usize {
    let first = text.chars().next().unwrap_or_default();
    let digits = text.bytes().take_while(u8::is_ascii_digit).count();
    let after = |index: usize| text[index..].chars().next();
    let ends = |index: usize| after(index).is_none_or(char::is_whitespace);
    let marker = match first {
        '#' => text.bytes().take_while(|byte| *byte == b'#').count(),
        '-' | '+' => 1,
        _ => 0,
    };
    let is_rule = first == '-' && text.len() > 2 && text.bytes().all(|byte| b"- ".contains(&byte));
    let is_setext = first == '=' && text.bytes().all(|byte| byte == b'=');
    if first == '>' || first == '|' || is_rule || is_setext || (marker > 0 && ends(marker)) {
        out.push('\\');
        out.push(first);
        return 1;
    }
    let is_number = (1..=9).contains(&digits) && matches!(after(digits), Some('.' | ')'));
    if is_number && ends(digits + 1) {
        out.push_str(&text[..digits]);
        out.push('\\');
        out.push_str(&text[digits..=digits]);
        return digits + 1;
    }
    let task = ["[ ]", "[x]", "[X]"]
        .iter()
        .any(|task| text.starts_with(task));
    if task {
        out.push_str("\\[");
        return 1;
    }
    0
}

/// Code inside of a line.
pub fn code(text: &str) -> String {
    let text = text.replace('\n', " ");
    if text.trim().is_empty() {
        return String::new();
    }
    let fence = "`".repeat(longest_run(&text) + 1);
    match text.starts_with('`') || text.ends_with('`') {
        true => format!("{fence} {text} {fence}"),
        false => format!("{fence}{text}{fence}"),
    }
}

/// How many backticks follow each other at most.
pub fn longest_run(text: &str) -> usize {
    let runs = text.split(|character| character != '`').map(str::len);
    runs.max().unwrap_or_default()
}

/// A formula between its marks. Spaces right inside them would make them plain text, and so would a
/// backslash at its end, which only makes a space or a line there.
pub fn formula(latex: &str) -> String {
    let latex = latex.trim_end_matches(|last: char| last == '\\' || last.is_whitespace());
    let latex = latex.split_whitespace().collect::<Vec<_>>().join(" ");
    match latex.is_empty() {
        true => String::new(),
        false => format!("${latex}$"),
    }
}

/// A link of Markdown to `address`, which shows `label`, Markdown itself.
pub fn web_link(label: &str, address: &str) -> String {
    let is_plain = address.ends_with(|last: char| last.is_ascii_alphanumeric() || last == '/');
    let is_web = address.starts_with("http://") || address.starts_with("https://");
    let shown = label.replace('\\', "");
    if label.is_empty() || shown == address {
        return match is_plain && is_web && !address.contains(char::is_whitespace) {
            true => address.to_owned(),
            false => format!("<{}>", encoded(address)),
        };
    }
    format!("[{label}]({})", encoded(address))
}

/// An address without the characters that end it in Markdown.
pub fn encoded(address: &str) -> String {
    let mut text = String::with_capacity(address.len());
    for character in address.trim().chars() {
        match character {
            '(' | ')' | '<' | '>' | '\\' => {
                write!(text, "%{:02X}", u32::from(character)).ok();
            }
            character if character.is_whitespace() || character.is_control() => {
                text.push_str("%20");
            }
            character => text.push(character),
        }
    }
    text
}
