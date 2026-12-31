use std::fmt::{self, Write as _};
use std::sync::Arc;

use cssparser::{Parser, Token, match_ignore_ascii_case};

use crate::Length;
use crate::diagnostic::Parse;
use crate::length::{Sign, parse_length};
use crate::parse::{Context, ParseValue, unsupported};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TrackBreadth {
    Length(Length),
    Fraction(f32),
    Auto,
    MinContent,
    MaxContent,
    /// Grows with its content up to a limit. Only the largest size of a track can be this.
    FitContent(Length),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Track {
    pub min: TrackBreadth,
    pub max: TrackBreadth,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Repetition {
    Count(u16),
    AutoFill,
    AutoFit,
}

#[derive(Clone, Debug, PartialEq)]
pub enum TrackEntry {
    Track(Track),
    Repeat {
        repetition: Repetition,
        tracks: Vec<Track>,
        /// The names of the lines around the repeated tracks, one more than there are tracks.
        line_names: Vec<Vec<Arc<str>>>,
    },
}

/// The rows or columns of a grid.
#[derive(Clone, Debug, PartialEq)]
pub struct TrackList {
    pub entries: Arc<[TrackEntry]>,
    /// The names of the lines around the entries, one more than there are entries.
    pub line_names: Arc<[Vec<Arc<str>>]>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GridLine {
    Auto,
    Index(i16),
    Span(u16),
    Named { name: Arc<str>, index: Option<i16> },
    NamedSpan(Arc<str>, u16),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GridFlow {
    pub is_column: bool,
    pub is_dense: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GridAreas {
    pub areas: Arc<[GridArea]>,
    pub rows: u16,
    pub columns: u16,
}

/// Lines count from 1.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GridArea {
    pub name: Arc<str>,
    pub row_start: u16,
    pub row_end: u16,
    pub column_start: u16,
    pub column_end: u16,
}

/// More tracks than any real grid has. Layout reserves memory for each.
const MAX_REPEATED_TRACKS: usize = 1000;

impl TrackBreadth {
    fn parse(input: &mut Parser<'_>, context: &Context) -> Parse<Self> {
        if let Ok(length) = input.try_parse(|input| parse_length(input, context, Sign::NonNegative))
        {
            return Ok(Self::Length(length));
        }
        match input.next()?.clone() {
            Token::Dimension {
                value, ref unit, ..
            } if unit.eq_ignore_ascii_case("fr") && value >= 0.0 => Ok(Self::Fraction(value)),
            Token::Ident(name) => match_ignore_ascii_case! { &name,
                "auto" => Ok(Self::Auto),
                "min-content" => Ok(Self::MinContent),
                "max-content" => Ok(Self::MaxContent),
                _ => unsupported(),
            },
            _ => unsupported(),
        }
    }
}

impl From<TrackBreadth> for Track {
    fn from(breadth: TrackBreadth) -> Self {
        let min = match breadth {
            TrackBreadth::Fraction(_) | TrackBreadth::FitContent(_) => TrackBreadth::Auto,
            breadth => breadth,
        };
        Self { min, max: breadth }
    }
}

impl Track {
    fn parse(input: &mut Parser<'_>, context: &Context) -> Parse<Self> {
        let function = input.try_parse(|input| -> Parse<Self> {
            let name = input.expect_function()?.clone();
            input.parse_nested_block(|input| {
                match_ignore_ascii_case! { &name,
                    "minmax" => {
                        let min = TrackBreadth::parse(input, context)?;
                        input.expect_comma()?;
                        let max = TrackBreadth::parse(input, context)?;
                        if matches!(min, TrackBreadth::Fraction(_)) {
                            return unsupported();
                        }
                        Ok(Self { min, max })
                    },
                    "fit-content" => {
                        let limit = parse_length(input, context, Sign::NonNegative)?;
                        Ok(TrackBreadth::FitContent(limit).into())
                    },
                    _ => unsupported(),
                }
            })
        });
        function.or_else(|_| TrackBreadth::parse(input, context).map(Self::from))
    }
}

fn parse_line_names(input: &mut Parser<'_>) -> Parse<Vec<Arc<str>>> {
    let mut names = Vec::new();
    while input.try_parse(Parser::expect_square_bracket_block).is_ok() {
        input.parse_nested_block(|input| -> Parse<()> {
            while !input.is_exhausted() {
                names.push(input.expect_ident()?.as_ref().into());
            }
            Ok(())
        })?;
    }
    Ok(names)
}

fn parse_repeat(input: &mut Parser<'_>, context: &Context) -> Parse<TrackEntry> {
    input.expect_function_matching("repeat")?;
    input.parse_nested_block(|input| {
        let repetition = match input.next()?.clone() {
            Token::Number {
                int_value: Some(count),
                ..
            } if count > 0 => Repetition::Count(u16::try_from(count).unwrap_or(u16::MAX)),
            Token::Ident(name) => match_ignore_ascii_case! { &name,
                "auto-fill" => Repetition::AutoFill,
                "auto-fit" => Repetition::AutoFit,
                _ => return unsupported(),
            },
            _ => return unsupported(),
        };
        input.expect_comma()?;
        let mut line_names = vec![parse_line_names(input)?];
        let mut tracks = Vec::new();
        while !input.is_exhausted() {
            tracks.push(Track::parse(input, context)?);
            line_names.push(parse_line_names(input)?);
        }
        let count = match repetition {
            Repetition::Count(count) => usize::from(count),
            Repetition::AutoFill | Repetition::AutoFit => 1,
        };
        if tracks.is_empty() || tracks.len().saturating_mul(count) > MAX_REPEATED_TRACKS {
            return unsupported();
        }
        Ok(TrackEntry::Repeat {
            repetition,
            tracks,
            line_names,
        })
    })
}

impl TrackList {
    /// The sizes of the tracks that a grid adds by itself, which can neither repeat nor have
    /// names.
    pub(crate) fn parse_tracks(input: &mut Parser<'_>, context: &Context) -> Parse<Self> {
        let mut entries = Vec::new();
        while entries.is_empty() || !input.is_exhausted() {
            entries.push(TrackEntry::Track(Track::parse(input, context)?));
        }
        Ok(Self::without_names(entries))
    }

    fn without_names(entries: Vec<TrackEntry>) -> Self {
        Self {
            line_names: vec![Vec::new(); entries.len() + 1].into(),
            entries: entries.into(),
        }
    }
}

impl ParseValue for TrackList {
    fn parse(input: &mut Parser<'_>, context: &Context) -> Parse<Self> {
        let mut line_names = vec![parse_line_names(input)?];
        let mut entries = Vec::new();
        while !input.is_exhausted() {
            let next = input
                .try_parse(|input| parse_repeat(input, context))
                .or_else(|_| {
                    input.try_parse(|input| Track::parse(input, context).map(TrackEntry::Track))
                });
            match next {
                Ok(entry) => entries.push(entry),
                Err(_) if !entries.is_empty() => break,
                Err(error) => return Err(error),
            }
            line_names.push(parse_line_names(input)?);
        }
        if entries.is_empty() {
            return unsupported();
        }
        Ok(Self {
            entries: entries.into(),
            line_names: line_names.into(),
        })
    }
}

impl ParseValue for GridLine {
    fn parse(input: &mut Parser<'_>, _: &Context) -> Parse<Self> {
        let mut is_span = false;
        let mut name: Option<Arc<str>> = None;
        let mut index = None;
        loop {
            let next = input.try_parse(|input| -> Parse<()> {
                match input.next()?.clone() {
                    Token::Ident(ident) if ident.eq_ignore_ascii_case("span") && !is_span => {
                        is_span = true;
                    }
                    Token::Ident(ident) if name.is_none() => name = Some(ident.as_ref().into()),
                    Token::Number {
                        int_value: Some(value),
                        ..
                    } if index.is_none() && value != 0 => {
                        index = Some(value.clamp(i16::MIN.into(), i16::MAX.into()) as i16);
                    }
                    _ => return unsupported(),
                }
                Ok(())
            });
            if next.is_err() {
                break;
            }
        }
        let count = match (is_span, index) {
            (true, Some(index)) if index < 0 => return unsupported(),
            (true, index) => index.unwrap_or(1).unsigned_abs(),
            (false, _) => 0,
        };
        match (is_span, name, index) {
            (true, Some(name), _) => Ok(Self::NamedSpan(name, count)),
            (true, None, Some(_)) => Ok(Self::Span(count)),
            (false, Some(name), None) if name.eq_ignore_ascii_case("auto") => Ok(Self::Auto),
            (false, Some(name), index) => Ok(Self::Named { name, index }),
            (false, None, Some(index)) => Ok(Self::Index(index)),
            (_, None, None) => unsupported(),
        }
    }
}

impl ParseValue for GridFlow {
    fn parse(input: &mut Parser<'_>, _: &Context) -> Parse<Self> {
        let mut flow = Self {
            is_column: false,
            is_dense: false,
        };
        let mut count = 0;
        while !input.is_exhausted() {
            let name = input.expect_ident_cloned()?;
            match_ignore_ascii_case! { &name,
                "row" => flow.is_column = false,
                "column" => flow.is_column = true,
                "dense" => flow.is_dense = true,
                _ => return unsupported(),
            }
            count += 1;
        }
        if count == 0 || count > 2 {
            return unsupported();
        }
        Ok(flow)
    }
}

impl GridAreas {
    /// The areas and the rows of `grid-template`, where a size can follow the names of each row.
    pub(crate) fn parse_with_rows(
        input: &mut Parser<'_>,
        context: &Context,
    ) -> Parse<(Self, TrackList)> {
        let mut names = Vec::new();
        let mut tracks = Vec::new();
        while let Ok(row) = input.try_parse(|input| input.expect_string_cloned()) {
            names.push(row);
            let track = input.try_parse(|input| Track::parse(input, context));
            tracks.push(TrackEntry::Track(
                track.unwrap_or_else(|_| TrackBreadth::Auto.into()),
            ));
        }
        let areas = Self::from_rows(names.iter().map(AsRef::as_ref));
        match areas {
            Some(areas) => Ok((areas, TrackList::without_names(tracks))),
            None => unsupported(),
        }
    }

    fn from_rows<'a>(rows: impl Iterator<Item = &'a str>) -> Option<Self> {
        let cells: Vec<Vec<&str>> = rows
            .map(|row| row.split_ascii_whitespace().collect())
            .collect();
        let columns = cells.first()?.len();
        if columns == 0 || cells.iter().any(|row| row.len() != columns) {
            return None;
        }
        let mut areas: Vec<GridArea> = Vec::new();
        for (row, names) in cells.iter().enumerate() {
            for (column, name) in names.iter().enumerate() {
                if name.bytes().all(|byte| byte == b'.') {
                    continue;
                }
                let row = u16::try_from(row + 1).ok()?;
                let column = u16::try_from(column + 1).ok()?;
                match areas.iter_mut().find(|area| &*area.name == *name) {
                    Some(area) => {
                        area.row_end = area.row_end.max(row + 1);
                        area.column_start = area.column_start.min(column);
                        area.column_end = area.column_end.max(column + 1);
                    }
                    None => areas.push(GridArea {
                        name: (*name).into(),
                        row_start: row,
                        row_end: row + 1,
                        column_start: column,
                        column_end: column + 1,
                    }),
                }
            }
        }
        let are_rectangles = areas.iter().all(|area| {
            let rows = usize::from(area.row_start - 1)..usize::from(area.row_end - 1);
            let columns = usize::from(area.column_start - 1)..usize::from(area.column_end - 1);
            cells[rows]
                .iter()
                .all(|row| row[columns.clone()].iter().all(|name| **name == *area.name))
        });
        are_rectangles.then_some(Self {
            areas: areas.into(),
            rows: u16::try_from(cells.len()).ok()?,
            columns: u16::try_from(columns).ok()?,
        })
    }
}

impl ParseValue for GridAreas {
    fn parse(input: &mut Parser<'_>, _: &Context) -> Parse<Self> {
        let mut rows = Vec::new();
        while !input.is_exhausted() {
            rows.push(input.expect_string_cloned()?);
        }
        Self::from_rows(rows.iter().map(AsRef::as_ref)).map_or_else(unsupported, Ok)
    }
}

impl fmt::Display for TrackBreadth {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Length(length) => length.fmt(formatter),
            Self::Fraction(factor) => write!(formatter, "{factor}fr"),
            Self::Auto => formatter.write_str("auto"),
            Self::MinContent => formatter.write_str("min-content"),
            Self::MaxContent => formatter.write_str("max-content"),
            Self::FitContent(limit) => write!(formatter, "fit-content({limit})"),
        }
    }
}

impl fmt::Display for Track {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if *self == Self::from(self.max) {
            return self.max.fmt(formatter);
        }
        write!(formatter, "minmax({}, {})", self.min, self.max)
    }
}

/// Writes tracks with the names of the lines between them.
fn write_tracks<T: fmt::Display>(
    formatter: &mut fmt::Formatter<'_>,
    tracks: &[T],
    line_names: &[Vec<Arc<str>>],
) -> fmt::Result {
    let mut is_first = true;
    let mut separate = |formatter: &mut fmt::Formatter<'_>| {
        if std::mem::take(&mut is_first) {
            Ok(())
        } else {
            formatter.write_char(' ')
        }
    };
    for (index, names) in line_names.iter().enumerate() {
        if !names.is_empty() {
            separate(formatter)?;
            write!(formatter, "[{}]", names.join(" "))?;
        }
        if let Some(track) = tracks.get(index) {
            separate(formatter)?;
            track.fmt(formatter)?;
        }
    }
    Ok(())
}

impl fmt::Display for TrackEntry {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Track(track) => track.fmt(formatter),
            Self::Repeat {
                repetition,
                tracks,
                line_names,
            } => {
                match repetition {
                    Repetition::Count(count) => write!(formatter, "repeat({count}, ")?,
                    Repetition::AutoFill => formatter.write_str("repeat(auto-fill, ")?,
                    Repetition::AutoFit => formatter.write_str("repeat(auto-fit, ")?,
                }
                write_tracks(formatter, tracks, line_names)?;
                formatter.write_char(')')
            }
        }
    }
}

impl fmt::Display for TrackList {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write_tracks(formatter, &self.entries, &self.line_names)
    }
}

impl fmt::Display for GridLine {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Auto => formatter.write_str("auto"),
            Self::Index(index) => index.fmt(formatter),
            Self::Span(count) => write!(formatter, "span {count}"),
            Self::Named { name, index: None } => formatter.write_str(name),
            Self::Named {
                name,
                index: Some(index),
            } => write!(formatter, "{index} {name}"),
            Self::NamedSpan(name, count) => write!(formatter, "span {count} {name}"),
        }
    }
}

impl fmt::Display for GridFlow {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(if self.is_column { "column" } else { "row" })?;
        if self.is_dense {
            formatter.write_str(" dense")?;
        }
        Ok(())
    }
}

impl fmt::Display for GridAreas {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        for row in 1..=self.rows {
            if row > 1 {
                formatter.write_char(' ')?;
            }
            formatter.write_char('"')?;
            for column in 1..=self.columns {
                if column > 1 {
                    formatter.write_char(' ')?;
                }
                let area = self.areas.iter().find(|area| {
                    (area.row_start..area.row_end).contains(&row)
                        && (area.column_start..area.column_end).contains(&column)
                });
                formatter.write_str(area.map_or(".", |area| &area.name))?;
            }
            formatter.write_char('"')?;
        }
        Ok(())
    }
}
