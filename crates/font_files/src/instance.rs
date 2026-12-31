use std::ops::RangeInclusive;

use ttf_parser::{Face, GlyphId, OutlineBuilder, Tag};

use crate::{
    FontError, FontFile, Format, MOST_BYTES,
    tables::{HEAD, put, tables_of, write_font},
};

const WEIGHT: Tag = Tag::from_bytes(b"wght");
const OPTICAL_SIZE: Tag = Tag::from_bytes(b"opsz");
/// The size of ordinary text, for fonts that change their shapes with it.
const TEXT_SIZE: f32 = 16.;

const GLYPHS: Tag = Tag::from_bytes(b"glyf");
const PLACES: Tag = Tag::from_bytes(b"loca");
const LIMITS: Tag = Tag::from_bytes(b"maxp");
const ADVANCES: Tag = Tag::from_bytes(b"hmtx");
const LINE: Tag = Tag::from_bytes(b"hhea");
const VARIATIONS: Tag = Tag::from_bytes(b"gvar");
/// What only fonts with variations have, and what holds only for the outlines that the file had.
const LEFT_OUT: [&[u8; 4]; 15] = [
    b"DSIG", b"HVAR", b"LTSH", b"MVAR", b"STAT", b"VDMX", b"VVAR", b"avar", b"cvar", b"cvt ",
    b"fpgm", b"fvar", b"gvar", b"hdmx", b"prep",
];

impl FontFile {
    /// The weights that a font with many of them has. `None` for one with a single weight.
    pub fn weights(&self) -> Option<RangeInclusive<f32>> {
        let face = Face::parse(&self.bytes, 0).ok()?;
        face.raw_face().table(VARIATIONS)?;
        let mut axes = face.variation_axes().into_iter();
        let axis = axes.find(|axis| axis.tag == WEIGHT)?;
        Some(axis.min_value..=axis.max_value)
    }

    /// The font with a single weight out of the many that it has. Systems differ in how they draw a
    /// font that has many, and some draw only the first.
    pub fn at_weight(&self, weight: f32) -> Result<Self, FontError> {
        self.redrawn(Some(weight), 0.)
    }

    /// The font leaning to the right, for a family without an italic one. `None` where the outlines
    /// are of the kind of OpenType.
    pub fn slanted(&self) -> Option<Result<Self, FontError>> {
        const SLANT: f32 = 0.2;
        (self.format == Format::TrueType).then(|| self.redrawn(None, SLANT))
    }

    fn redrawn(&self, weight: Option<f32>, slant: f32) -> Result<Self, FontError> {
        let mut face = Face::parse(&self.bytes, 0).map_err(|_| FontError::Broken)?;
        if let Some(weight) = weight {
            for (axis, value) in [(OPTICAL_SIZE, TEXT_SIZE), (WEIGHT, weight)] {
                face.set_variation(axis, value).ok_or(FontError::Broken)?;
            }
        }
        let drawn = Drawn::new(&face, slant)?;
        let mut tables = tables_of(&face);
        tables.retain(|(tag, _)| !LEFT_OUT.contains(&&tag.to_bytes()));
        for (tag, table) in &mut tables {
            match *tag {
                HEAD => put(table, LONG_PLACES, 1),
                LINE => put(table, ADVANCE_COUNT, face.number_of_glyphs()),
                LIMITS => drawn.set_limits(table),
                GLYPHS => table.clone_from(&drawn.glyphs),
                PLACES => table.clone_from(&drawn.places),
                ADVANCES => table.clone_from(&drawn.advances),
                _ => {}
            }
        }
        Self::read(write_font(&self.bytes[..4], &tables))
    }
}

/// In `head`, whether `loca` holds numbers of four bytes.
const LONG_PLACES: usize = 50;
/// In `hhea`, how many glyphs have an advance of their own in `hmtx`.
const ADVANCE_COUNT: usize = 34;

#[derive(Default)]
struct Drawn {
    glyphs: Vec<u8>,
    places: Vec<u8>,
    advances: Vec<u8>,
    most_points: u16,
    most_contours: u16,
}

impl Drawn {
    fn new(face: &Face, slant: f32) -> Result<Self, FontError> {
        let mut drawn = Self::default();
        for glyph in (0..face.number_of_glyphs()).map(GlyphId) {
            drawn
                .places
                .extend((drawn.glyphs.len() as u32).to_be_bytes());
            let mut outline = Outline {
                slant,
                contours: Vec::new(),
                points: 0,
            };
            face.outline_glyph(glyph, &mut outline);
            let left = outline.left();
            drawn.add(&outline)?;
            let advance = face.glyph_hor_advance(glyph).unwrap_or_default();
            drawn.advances.extend(advance.to_be_bytes());
            drawn.advances.extend(left.to_be_bytes());
            if drawn.glyphs.len() > MOST_BYTES {
                return Err(FontError::TooLarge);
            }
        }
        drawn
            .places
            .extend((drawn.glyphs.len() as u32).to_be_bytes());
        Ok(drawn)
    }

    fn add(&mut self, outline: &Outline) -> Result<(), FontError> {
        let count = |number: usize| u16::try_from(number).map_err(|_| FontError::TooLarge);
        if outline.points == 0 {
            return Ok(());
        }
        self.most_points = self.most_points.max(count(outline.points)?);
        self.most_contours = self.most_contours.max(count(outline.contours.len())?);
        outline.write(&mut self.glyphs);
        Ok(())
    }

    fn set_limits(&self, table: &mut [u8]) {
        const POINTS: usize = 6;
        const CONTOURS: usize = 8;
        /// What glyphs made of others and instructions need, of which none are left.
        const UNUSED: [usize; 9] = [10, 12, 16, 18, 20, 22, 24, 26, 28];
        const DEPTH: usize = 30;
        put(table, POINTS, self.most_points);
        put(table, CONTOURS, self.most_contours);
        for at in UNUSED.into_iter().chain([DEPTH]) {
            put(table, at, 0);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Point {
    x: i16,
    y: i16,
    is_on_curve: bool,
}

struct Outline {
    /// How far right a point goes for each step up.
    slant: f32,
    contours: Vec<Vec<Point>>,
    /// How many were asked for.
    points: usize,
}

impl Outline {
    /// A glyph made of others that are made of others can ask for points without end.
    fn is_full(&self) -> bool {
        self.points > usize::from(u16::MAX)
    }

    fn point(&mut self, x: f32, y: f32, is_on_curve: bool) {
        self.points = self.points.saturating_add(1);
        if self.is_full() {
            return;
        }
        let point = Point {
            x: (x + y * self.slant).round() as i16,
            y: y.round() as i16,
            is_on_curve,
        };
        if let Some(contour) = self.contours.last_mut() {
            contour.push(point);
        }
    }

    fn all(&self) -> impl Iterator<Item = Point> + '_ {
        self.contours.iter().flatten().copied()
    }

    fn left(&self) -> i16 {
        self.all().map(|point| point.x).min().unwrap_or_default()
    }

    fn write(&self, glyphs: &mut Vec<u8>) {
        const ON_CURVE: u8 = 1;
        const OVERLAPS: u8 = 1 << 6;
        let (mut xs, mut ys) = (Deltas::new(1 << 1, 1 << 4), Deltas::new(1 << 2, 1 << 5));
        let mut flags = Vec::new();
        for point in self.all() {
            let mut flag = xs.add(point.x) | ys.add(point.y);
            if point.is_on_curve {
                flag |= ON_CURVE;
            }
            // Parts of these fonts lie over each other, and the first flag says so.
            if flags.is_empty() {
                flag |= OVERLAPS;
            }
            flags.push(flag);
        }
        glyphs.extend((self.contours.len() as u16).to_be_bytes());
        for side in [xs.least, ys.least, xs.most, ys.most] {
            glyphs.extend(side.to_be_bytes());
        }
        let mut end = 0_u16;
        for contour in &self.contours {
            end = end.wrapping_add(contour.len() as u16);
            glyphs.extend(end.wrapping_sub(1).to_be_bytes());
        }
        let instructions = 0_u16;
        glyphs.extend(instructions.to_be_bytes());
        glyphs.extend(flags);
        glyphs.extend(xs.bytes);
        glyphs.extend(ys.bytes);
        glyphs.resize(glyphs.len().next_multiple_of(4), 0);
    }
}

/// The places of points along one axis, each written as how far it is from the one before.
struct Deltas {
    /// Flags for a distance of one byte, and for none or, with that one, a distance to the right.
    short: u8,
    same: u8,
    last: i16,
    least: i16,
    most: i16,
    bytes: Vec<u8>,
}

impl Deltas {
    fn new(short: u8, same: u8) -> Self {
        Self {
            short,
            same,
            last: 0,
            least: i16::MAX,
            most: i16::MIN,
            bytes: Vec::new(),
        }
    }

    fn add(&mut self, place: i16) -> u8 {
        let delta = place.wrapping_sub(self.last);
        self.last = place;
        self.least = self.least.min(place);
        self.most = self.most.max(place);
        match (delta, u8::try_from(delta.unsigned_abs())) {
            (0, _) => self.same,
            (_, Ok(distance)) => {
                self.bytes.push(distance);
                match delta > 0 {
                    true => self.short | self.same,
                    false => self.short,
                }
            }
            _ => {
                self.bytes.extend(delta.to_be_bytes());
                0
            }
        }
    }
}

impl OutlineBuilder for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        if !self.is_full() {
            self.contours.push(Vec::new());
        }
        self.point(x, y, true);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.point(x, y, true);
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.point(x1, y1, false);
        self.point(x, y, true);
    }

    fn curve_to(&mut self, _: f32, _: f32, _: f32, _: f32, x: f32, y: f32) {
        debug_assert!(false, "this kind of outline has no such curves");
        self.point(x, y, true);
    }

    fn close(&mut self) {
        if !self.is_full()
            && let Some(contour) = self.contours.last_mut()
            && contour.len() > 1
            && contour.first() == contour.last()
        {
            contour.pop();
            self.points -= 1;
        }
    }
}
