//! Checks and unpacks the fonts that themes bring, which come from strangers.

mod effort;
mod instance;
mod rename;
mod tables;
mod unpack;

use language::tr;
use ttf_parser::{Face, OutlineBuilder};

pub use rename::Naming;

language::translations!();

/// For one font, before and after it is unpacked.
pub const MOST_BYTES: usize = 32 * 1024 * 1024;
/// For all fonts of one theme.
pub const MOST_BYTES_OF_THEME: usize = 64 * 1024 * 1024;
/// For one theme.
pub const MOST_FILES: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, thiserror::Error)]
pub enum FontError {
    #[error("{}", tr!("the file is damaged or not a font"))]
    Broken,
    #[error("{}", tr!("the file is too large"))]
    TooLarge,
    /// The font is empty, or has only symbols or the letters of another script.
    #[error("{}", tr!("the font lacks the basic letters and digits"))]
    LacksLetters,
}

/// How the outlines of a font are kept, which its file name tells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    TrueType,
    OpenType,
}

/// A TrueType or OpenType font that can write ordinary text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FontFile {
    bytes: Vec<u8>,
    format: Format,
}

impl FontFile {
    /// Checks a TrueType or OpenType font.
    pub fn read(bytes: Vec<u8>) -> Result<Self, FontError> {
        if bytes.len() > MOST_BYTES {
            return Err(FontError::TooLarge);
        }
        let format = match bytes.get(..4) {
            Some([0, 1, 0, 0] | b"true") => Format::TrueType,
            Some(b"OTTO") => Format::OpenType,
            _ => return Err(FontError::Broken),
        };
        let face = Face::parse(&bytes, 0).map_err(|_| FontError::Broken)?;
        // Tables that lie over each other would make a small file grow without end.
        let tables = face.raw_face().table_records.into_iter();
        let size: u64 = tables.map(|table| u64::from(table.length)).sum();
        if size > MOST_BYTES as u64 {
            return Err(FontError::TooLarge);
        }
        effort::check(&face).ok_or(FontError::Broken)?;
        if !writes_text(&face) {
            return Err(FontError::LacksLetters);
        }
        Ok(Self { bytes, format })
    }

    /// Like [`read`](Self::read), for a font that may also be packed for the web, as WOFF or WOFF2.
    pub fn unpack(bytes: Vec<u8>) -> Result<Self, FontError> {
        if bytes.len() > MOST_BYTES {
            return Err(FontError::TooLarge);
        }
        Self::read(unpack::unpack(bytes)?)
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }

    pub fn format(&self) -> Format {
        self.format
    }
}

impl Format {
    pub fn extension(self) -> &'static str {
        match self {
            Self::TrueType => "ttf",
            Self::OpenType => "otf",
        }
    }
}

fn writes_text(face: &Face) -> bool {
    let mut letters = ('a'..='z').chain('A'..='Z').chain('0'..='9');
    letters.all(|letter| {
        let glyph = face.glyph_index(letter);
        glyph.is_some_and(|glyph| face.outline_glyph(glyph, &mut Discard).is_some())
    })
}

struct Discard;

impl OutlineBuilder for Discard {
    fn move_to(&mut self, _: f32, _: f32) {}
    fn line_to(&mut self, _: f32, _: f32) {}
    fn quad_to(&mut self, _: f32, _: f32, _: f32, _: f32) {}
    fn curve_to(&mut self, _: f32, _: f32, _: f32, _: f32, _: f32, _: f32) {}
    fn close(&mut self) {}
}
