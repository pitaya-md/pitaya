//! How much there is to draw. A font of a few kilobytes can ask for more than a computer ever
//! finishes, with glyphs made of others that are made of others.

use std::ops::{Range, RangeInclusive};

use ttf_parser::{Face, Tag};

use crate::tables::{HEAD, long, short};

/// For one glyph and for all, in points or steps. Those of real fonts take far less.
const MOST_FOR_GLYPH: u64 = 1 << 20;
const MOST_FOR_FONT: u64 = 1 << 26;

/// `None` for a font that asks for too much, or in a way that no real font does.
pub(crate) fn check(face: &Face) -> Option<()> {
    let table = |tag| face.raw_face().table(Tag::from_bytes(tag));
    if table(b"CFF2").is_some() {
        return None;
    }
    if let Some(glyphs) = table(b"glyf") {
        let outlines = Outlines {
            glyphs,
            places: table(b"loca")?,
            has_long_places: short(face.raw_face().table(HEAD)?, 50)? != 0,
            variations: table(b"gvar"),
        };
        outlines.check(face.number_of_glyphs())?;
    }
    match table(b"CFF ") {
        Some(cff) => Programs::read(cff)?.check(),
        None => Some(()),
    }
}

fn add(total: &mut u64, effort: u64) -> Option<()> {
    *total += effort;
    (effort <= MOST_FOR_GLYPH && *total <= MOST_FOR_FONT).then_some(())
}

/// The outlines of TrueType.
struct Outlines<'a> {
    glyphs: &'a [u8],
    places: &'a [u8],
    has_long_places: bool,
    variations: Option<&'a [u8]>,
}

#[derive(Clone, Copy)]
enum Effort {
    Unknown,
    /// Asked for while it is counted, so the glyph is a part of itself.
    Counting,
    Known(u64),
}

impl Outlines<'_> {
    fn check(&self, count: u16) -> Option<()> {
        let mut known = vec![Effort::Unknown; usize::from(count)];
        let mut total = 0;
        (0..count).try_for_each(|glyph| add(&mut total, self.effort(glyph, 0, &mut known)?))
    }

    fn effort(&self, glyph: u16, depth: u8, known: &mut [Effort]) -> Option<u64> {
        const MOST_DEPTH: u8 = 32;
        match known.get(usize::from(glyph)) {
            None => return Some(0),
            Some(Effort::Known(effort)) => return Some(*effort),
            Some(Effort::Counting) => return None,
            Some(Effort::Unknown) if depth > MOST_DEPTH => return None,
            Some(Effort::Unknown) => known[usize::from(glyph)] = Effort::Counting,
        }
        let mut parts = 0;
        let mut of_parts = 0;
        let data = self.glyph(glyph).unwrap_or_default();
        match short(data, 0).map(|contours| contours as i16) {
            None => {}
            Some(contours @ 0..) => {
                let last = 10 + 2 * usize::from(contours as u16).saturating_sub(1);
                parts = short(data, last).map_or(0, |last| u64::from(last) + 1);
            }
            Some(_) => {
                for part in Parts(data.get(10..)) {
                    parts += 1;
                    of_parts += self.effort(part, depth + 1, known)?;
                    if of_parts > MOST_FOR_GLYPH {
                        return None;
                    }
                }
            }
        }
        let effort = of_parts + self.varied(glyph, parts);
        known[usize::from(glyph)] = Effort::Known(effort);
        Some(effort)
    }

    fn glyph(&self, glyph: u16) -> Option<&[u8]> {
        let range = range(self.places, 0, self.has_long_places, glyph)?;
        self.glyphs.get(range)
    }

    /// Each variation of a glyph moves each of its points.
    fn varied(&self, glyph: u16, points: u64) -> u64 {
        const TUPLES: u16 = 0x0FFF;
        let count = || {
            let table = self.variations?;
            let axes = short(table, 4)?;
            let has_long_places = short(table, 14)? & 1 != 0;
            let start = long(table, 16)? as usize;
            let range = range(table, 20, has_long_places, glyph)?;
            let tuples = short(table.get(start..)?.get(range)?, 0)? & TUPLES;
            Some((u64::from(axes), u64::from(tuples)))
        };
        let (axes, tuples) = count().unwrap_or_default();
        points + (points + axes) * tuples
    }
}

/// Where a glyph is, by a list that begins at `start`.
fn range(list: &[u8], start: usize, is_long: bool, glyph: u16) -> Option<Range<usize>> {
    let place = |index: usize| match is_long {
        true => long(list, start + index * 4).map(|place| place as usize),
        false => short(list, start + index * 2).map(|place| usize::from(place) * 2),
    };
    let glyph = usize::from(glyph);
    Some(place(glyph)?..place(glyph + 1)?)
}

/// The glyphs that another is made of.
struct Parts<'a>(Option<&'a [u8]>);

impl Iterator for Parts<'_> {
    type Item = u16;

    fn next(&mut self) -> Option<u16> {
        const HAS_WORDS: u16 = 1;
        const HAS_SCALE: u16 = 1 << 3;
        const HAS_MORE: u16 = 1 << 5;
        const HAS_TWO_SCALES: u16 = 1 << 6;
        const HAS_MATRIX: u16 = 1 << 7;
        let data = self.0.take()?;
        let (flags, glyph) = (short(data, 0)?, short(data, 2)?);
        let has = |flag| flags & flag != 0;
        let place = if has(HAS_WORDS) { 4 } else { 2 };
        let shape = match () {
            () if has(HAS_SCALE) => 2,
            () if has(HAS_TWO_SCALES) => 4,
            () if has(HAS_MATRIX) => 8,
            () => 0,
        };
        self.0 = data.get(4 + place + shape..).filter(|_| has(HAS_MORE));
        Some(glyph)
    }
}

/// The outlines of OpenType, which are programs that call others.
struct Programs<'a> {
    glyphs: Index<'a>,
    shared: Index<'a>,
    /// What the programs of a glyph may call besides, by the part of the font that it is in.
    own: Vec<Index<'a>>,
    part_of_glyph: Option<&'a [u8]>,
}

impl<'a> Programs<'a> {
    fn read(cff: &'a [u8]) -> Option<Self> {
        const GLYPHS: u16 = 17;
        const PARTS: u16 = 0x0C24;
        const PART_OF_GLYPH: u16 = 0x0C25;
        let (_names, rest) = Index::read(cff.get(usize::from(*cff.get(2)?)..)?)?;
        let (fonts, rest) = Index::read(rest)?;
        let (_texts, rest) = Index::read(rest)?;
        let (shared, _) = Index::read(rest)?;
        let font = fonts.get(0)?;
        let at = |key| cff.get(value(font, key)?[1]..);
        let own = match at(PARTS) {
            Some(parts) => {
                let parts = Index::read(parts)?.0;
                let parts = (0..parts.count).filter_map(|part| parts.get(part));
                parts.map(|part| own_programs(cff, part)).collect()
            }
            None => vec![own_programs(cff, font)],
        };
        Some(Self {
            glyphs: Index::read(at(GLYPHS)?)?.0,
            shared,
            own,
            part_of_glyph: at(PART_OF_GLYPH),
        })
    }

    fn check(&self) -> Option<()> {
        let mut total = 0;
        (0..self.glyphs.count).try_for_each(|glyph| {
            let mut run = Run {
                shared: self.shared,
                own: self.own.get(self.part(glyph)).copied().unwrap_or_default(),
                numbers: Vec::new(),
                stems: 0,
                steps: 0,
            };
            run.program(self.glyphs.get(glyph).unwrap_or_default(), 0)?;
            add(&mut total, run.steps)
        })
    }

    fn part(&self, glyph: usize) -> usize {
        let find = || {
            let list = self.part_of_glyph?;
            if *list.first()? == 0 {
                return list.get(1 + glyph).copied();
            }
            let (ranges, _) = list.get(3..)?.as_chunks::<3>();
            let ranges = ranges.iter().take(usize::from(short(list, 1)?));
            let is_before =
                |range: &&[u8; 3]| usize::from(u16::from_be_bytes([range[0], range[1]])) <= glyph;
            ranges.take_while(is_before).last().map(|range| range[2])
        };
        find().map_or(0, usize::from)
    }
}

/// The programs that only one part of a font calls, which `font` says where to find.
fn own_programs<'a>(cff: &'a [u8], font: &[u8]) -> Index<'a> {
    const PRIVATE: u16 = 18;
    const PROGRAMS: u16 = 19;
    let find = || {
        let [size, at] = value(font, PRIVATE)?;
        let private = cff.get(at..)?;
        let [_, programs] = value(private.get(..size)?, PROGRAMS)?;
        Some(Index::read(private.get(programs..)?)?.0)
    };
    find().unwrap_or_default()
}

/// Goes through what a glyph does without drawing it.
struct Run<'a> {
    shared: Index<'a>,
    own: Index<'a>,
    numbers: Vec<i32>,
    stems: usize,
    steps: u64,
}

impl Run<'_> {
    /// `Some(false)` when the glyph ends here.
    fn program(&mut self, program: &[u8], depth: u8) -> Option<bool> {
        const MOST_DEPTH: u8 = 10;
        const STEMS: [u8; 4] = [1, 3, 18, 23];
        const MASKS: [u8; 2] = [19, 20];
        const CALL_OWN: u8 = 10;
        const CALL_SHARED: u8 = 29;
        const RETURN: u8 = 11;
        const END: u8 = 14;
        const TWO_BYTES: u8 = 12;
        /// The other operators of two bytes count and compare, which no font does today.
        const CURVES: RangeInclusive<u8> = 34..=37;

        let mut at = 0;
        while let Some(&operator) = program.get(at) {
            self.steps += 1;
            if self.steps > MOST_FOR_GLYPH {
                return None;
            }
            if let Some((number, length)) = number(&program[at..], Numbers::OfProgram) {
                self.numbers.push(number);
                at += length;
                continue;
            }
            at += 1;
            match operator {
                CALL_OWN | CALL_SHARED => {
                    let programs = match operator {
                        CALL_OWN => self.own,
                        _ => self.shared,
                    };
                    let called = self
                        .numbers
                        .pop()
                        .and_then(|number| programs.called(number));
                    let Some(called) = called.filter(|_| depth < MOST_DEPTH) else {
                        return Some(false);
                    };
                    if !self.program(called, depth + 1)? {
                        return Some(false);
                    }
                    continue;
                }
                RETURN => return Some(true),
                END => return Some(false),
                TWO_BYTES if !CURVES.contains(program.get(at)?) => return None,
                TWO_BYTES => at += 1,
                _ if STEMS.contains(&operator) => self.stems += self.numbers.len() / 2,
                _ if MASKS.contains(&operator) => {
                    self.stems += self.numbers.len() / 2;
                    at += self.stems.div_ceil(8);
                }
                _ => {}
            }
            self.numbers.clear();
        }
        Some(true)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Numbers {
    OfProgram,
    OfDictionary,
}

/// The number that `bytes` begin with, without its fraction, and how many bytes it takes.
fn number(bytes: &[u8], kind: Numbers) -> Option<(i32, usize)> {
    let first = *bytes.first()?;
    let next = |at: usize| bytes.get(at).copied().map(i32::from);
    let whole = |range: Range<usize>| {
        let bytes = bytes.get(range)?;
        let sign = if bytes[0] & 0x80 == 0 { 0 } else { -1 };
        Some(
            bytes
                .iter()
                .fold(sign, |number, byte| number << 8 | i32::from(*byte)),
        )
    };
    Some(match (first, kind) {
        (28, _) => (whole(1..3)?, 3),
        (29, Numbers::OfDictionary) => (whole(1..5)?, 5),
        (30, Numbers::OfDictionary) => {
            let is_last = |byte: &u8| byte & 0x0F == 0x0F;
            (0, bytes.iter().skip(1).position(is_last)? + 2)
        }
        (32..=246, _) => (i32::from(first) - 139, 1),
        (247..=250, _) => ((i32::from(first) - 247) * 256 + next(1)? + 108, 2),
        (251..=254, _) => (-(i32::from(first) - 251) * 256 - next(1)? - 108, 2),
        (255, Numbers::OfProgram) => (whole(1..3)?, 5),
        _ => return None,
    })
}

/// The last two numbers of an entry, of which the first is zero when there is only one.
fn value(dictionary: &[u8], key: u16) -> Option<[usize; 2]> {
    let mut at = 0;
    let mut numbers = [0, 0];
    while let Some(&operator) = dictionary.get(at) {
        if let Some((number, length)) = number(&dictionary[at..], Numbers::OfDictionary) {
            numbers = [numbers[1], number];
            at += length;
            continue;
        }
        let is_long = operator == 12;
        let found = match is_long {
            true => short(dictionary, at)?,
            false => u16::from(operator),
        };
        if found == key {
            let [first, last] = numbers.map(|number| usize::try_from(number).ok());
            return Some([first?, last?]);
        }
        numbers = [0, 0];
        at += if is_long { 2 } else { 1 };
    }
    None
}

/// A list of pieces of a font.
#[derive(Clone, Copy, Debug, Default)]
struct Index<'a> {
    count: usize,
    /// How many bytes tell where a piece is.
    size: usize,
    places: &'a [u8],
    /// Places count from one.
    data: &'a [u8],
}

impl<'a> Index<'a> {
    /// Gives what follows it, too.
    fn read(bytes: &'a [u8]) -> Option<(Self, &'a [u8])> {
        let count = usize::from(short(bytes, 0)?);
        if count == 0 {
            return Some((Self::default(), &bytes[2..]));
        }
        let size = usize::from(*bytes.get(2)?);
        if !(1..=4).contains(&size) {
            return None;
        }
        let (places, data) = bytes[3..].split_at_checked((count + 1) * size)?;
        let index = Self {
            count,
            size,
            places,
            data,
        };
        Some((index, data.get(index.place(count)?..)?))
    }

    fn place(&self, index: usize) -> Option<usize> {
        let place = self.places.get(index * self.size..)?.get(..self.size)?;
        let place = place
            .iter()
            .fold(0, |place, byte| place << 8 | usize::from(*byte));
        place.checked_sub(1)
    }

    fn get(&self, index: usize) -> Option<&'a [u8]> {
        let end = self.place(index + 1).filter(|_| index < self.count)?;
        self.data.get(self.place(index)?..end)
    }

    /// The program that a glyph calls by this number.
    fn called(&self, number: i32) -> Option<&'a [u8]> {
        let middle = match self.count {
            ..1_240 => 107,
            1_240..33_900 => 1_131,
            _ => 32_768,
        };
        self.get(usize::try_from(number + middle).ok()?)
    }
}
