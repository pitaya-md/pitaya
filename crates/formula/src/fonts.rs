use std::{borrow::Cow, collections::HashMap, sync::LazyLock};

use ratex_font::{FontId, katex_ttf_glyph_char};
use ratex_layout::FallbackGlyphMetrics;
use ttf_parser::{Face, GlyphId, OutlineBuilder};

use crate::{FormulaError, Segment};

const FACES: [FontId; 19] = [
    FontId::MainRegular,
    FontId::MathItalic,
    FontId::AmsRegular,
    FontId::CaligraphicRegular,
    FontId::FrakturRegular,
    FontId::FrakturBold,
    FontId::MainBold,
    FontId::MainBoldItalic,
    FontId::MainItalic,
    FontId::MathBoldItalic,
    FontId::SansSerifBold,
    FontId::SansSerifItalic,
    FontId::SansSerifRegular,
    FontId::ScriptRegular,
    FontId::Size1Regular,
    FontId::Size2Regular,
    FontId::Size3Regular,
    FontId::Size4Regular,
    FontId::TypewriterRegular,
];

static KATEX: LazyLock<HashMap<FontId, Face<'static>>> = LazyLock::new(|| {
    let faces = FACES.into_iter().filter_map(|id| {
        let bytes = ratex_katex_fonts::ttf_bytes(&format!("KaTeX_{}.ttf", id.as_str()))?;
        let Cow::Borrowed(bytes) = bytes else {
            return None;
        };
        Some((id, Face::parse(bytes, 0).ok()?))
    });
    faces.collect()
});

/// A font of the system for what those of KaTeX lack, such as Chinese and Cyrillic.
static SYSTEM: LazyLock<Option<Face<'static>>> = LazyLock::new(|| {
    let bytes = ratex_unicode_font::unicode_font_data_ref()?.as_slice();
    let index = ratex_unicode_font::unicode_font_face_index().unwrap_or_default();
    Face::parse(bytes, index).ok()
});

/// A font for whoever has to lay out text and has none.
pub fn plain_font() -> Option<Cow<'static, [u8]>> {
    ratex_katex_fonts::ttf_bytes("KaTeX_Main-Regular.ttf")
}

/// The room that a character takes when it comes from the system.
pub(crate) fn fallback_metrics(character: char) -> Option<FallbackGlyphMetrics> {
    if character.is_ascii() || KATEX.values().any(|face| has(face, character)) {
        return None;
    }
    let face = SYSTEM.as_ref()?;
    let glyph = face.glyph_index(character)?;
    let em = f64::from(face.units_per_em());
    let bounds = face.glyph_bounding_box(glyph)?;
    Some(FallbackGlyphMetrics {
        width: f64::from(face.glyph_hor_advance(glyph)?) / em,
        height: (f64::from(bounds.y_max) / em).max(0.),
        depth: (f64::from(-bounds.y_min) / em).max(0.),
    })
}

fn has(face: &Face<'_>, character: char) -> bool {
    face.glyph_index(character).is_some()
}

/// The shape of a character whose baseline starts at `origin`. It is empty for a space.
pub(crate) fn outline(
    font: &str,
    code: u32,
    origin: [f64; 2],
    size: f64,
) -> Result<Vec<Segment>, FormulaError> {
    let id = FontId::parse(font).unwrap_or(FontId::MainRegular);
    let character = katex_ttf_glyph_char(id, code);
    let own = [KATEX.get(&id), KATEX.get(&FontId::MainRegular)];
    let own = own.into_iter().flatten().find_map(|face| {
        let glyph = face.glyph_index(character)?;
        Some(path(face, glyph, origin, size))
    });
    if let Some(path) = own {
        return Ok(path);
    }
    let path = SYSTEM.as_ref().and_then(|face| {
        let glyph = face.glyph_index(character)?;
        Some(path(face, glyph, origin, size))
    });
    match path {
        // Nothing is left of a character that a font only has as a picture.
        Some(path) if !path.is_empty() || character.is_whitespace() => Ok(path),
        _ => Err(FormulaError::Character(character)),
    }
}

fn path(face: &Face<'_>, glyph: GlyphId, origin: [f64; 2], size: f64) -> Vec<Segment> {
    let mut pen = Pen {
        origin,
        scale: size / f64::from(face.units_per_em()),
        path: Vec::new(),
    };
    face.outline_glyph(glyph, &mut pen);
    pen.path
}

struct Pen {
    origin: [f64; 2],
    scale: f64,
    path: Vec<Segment>,
}

impl Pen {
    fn at(&self, x: f32, y: f32) -> [f64; 2] {
        let [left, baseline] = self.origin;
        [
            left + f64::from(x) * self.scale,
            baseline - f64::from(y) * self.scale,
        ]
    }
}

impl OutlineBuilder for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.path.push(Segment::Move(self.at(x, y)));
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.path.push(Segment::Line(self.at(x, y)));
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let segment = Segment::Quadratic(self.at(x1, y1), self.at(x, y));
        self.path.push(segment);
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let segment = Segment::Cubic(self.at(x1, y1), self.at(x2, y2), self.at(x, y));
        self.path.push(segment);
    }

    fn close(&mut self) {
        self.path.push(Segment::Close);
    }
}
