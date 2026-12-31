use serde::{Deserialize, Serialize};
use std::ops::Range;

/// The most pixels that the picture of a page has, whatever size it is asked for.
const MAX_PIXELS: f32 = 16_000_000.;
/// The longest side of a picture that graphics cards take.
const MAX_SIDE: f32 = 8192.;

/// The size of a page in points, 72 for an inch, as it is shown.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct PageSize {
    pub width: f32,
    pub height: f32,
}

impl PageSize {
    const MAX: f32 = 20_000.;

    /// Some size for any page, also when the file names none that makes sense.
    pub(crate) fn sane(self) -> Self {
        let side = |side: f32, usual: f32| {
            if side.is_finite() && side >= 1. {
                side.min(Self::MAX)
            } else {
                usual
            }
        };
        Self {
            width: side(self.width, 612.),
            height: side(self.height, 792.),
        }
    }

    /// The size of a picture with `scale` pixels for a point, or a smaller one of the same shape
    /// when that is too large.
    pub fn pixels(self, scale: f32) -> PixelSize {
        let area = self.width * self.height;
        let scale = scale
            .min((MAX_PIXELS / area).sqrt())
            .min(MAX_SIDE / self.width.max(self.height));
        PixelSize {
            width: (self.width * scale).round().max(1.) as u16,
            height: (self.height * scale).round().max(1.) as u16,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PixelSize {
    pub width: u16,
    pub height: u16,
}

impl PixelSize {
    /// The length of a picture with four bytes for each pixel.
    pub(crate) fn byte_len(self) -> usize {
        usize::from(self.width) * usize::from(self.height) * 4
    }
}

/// A place on a page in points from its top left corner.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl Rect {
    pub fn width(&self) -> f32 {
        self.right - self.left
    }

    pub fn height(&self) -> f32 {
        self.bottom - self.top
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        self.left <= x && x <= self.right && self.top <= y && y <= self.bottom
    }

    pub fn union(&self, other: &Self) -> Self {
        Self {
            left: self.left.min(other.left),
            top: self.top.min(other.top),
            right: self.right.max(other.right),
            bottom: self.bottom.max(other.bottom),
        }
    }

    /// Whether both are on one line of text.
    pub(crate) fn is_beside(&self, other: &Self) -> bool {
        let overlap = self.bottom.min(other.bottom) - self.top.max(other.top);
        overlap > self.height().min(other.height()) / 2.
    }
}

/// Where a character is.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct CharBox {
    /// The offset in the text of the page. It goes on to that of the next one.
    pub start: usize,
    pub bounds: Rect,
}

/// The text of a page, with its links.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PageText {
    pub text: String,
    /// In the order of the text. Blanks and line breaks that the file does not have are in the text
    /// and have no box.
    pub chars: Vec<CharBox>,
    pub links: Vec<Link>,
    /// Whether the page has characters that no font could draw.
    pub has_missing: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Link {
    pub bounds: Rect,
    pub target: LinkTarget,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum LinkTarget {
    Web(WebAddress),
    /// A page of the same file, counted from 0, and how far down on it in points.
    Page {
        index: usize,
        top: Option<f32>,
    },
}

/// An address that may open in the browser or the mail app.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct WebAddress(String);

impl WebAddress {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl From<WebAddress> for String {
    fn from(address: WebAddress) -> Self {
        address.0
    }
}

impl TryFrom<String> for WebAddress {
    type Error = &'static str;

    fn try_from(address: String) -> Result<Self, Self::Error> {
        let scheme = address.split_once(':').map(|(scheme, _)| scheme);
        let is_web = scheme.is_some_and(|scheme| {
            let mut allowed = ["http", "https", "mailto"].iter();
            allowed.any(|allowed| scheme.eq_ignore_ascii_case(allowed))
        });
        if is_web && !address.contains(char::is_control) {
            Ok(Self(address))
        } else {
            Err("a link may only lead to a web page or a mail address")
        }
    }
}

impl PageText {
    /// Whether the offsets fit the text and the links lead to one of `pages`.
    pub(crate) fn is_valid(&self, pages: usize) -> bool {
        let starts = self.chars.iter().map(|char| char.start);
        starts.clone().is_sorted()
            && starts
                .clone()
                .all(|start| start < self.text.len() && self.text.is_char_boundary(start))
            && self.links.iter().all(|link| match link.target {
                LinkTarget::Web(_) => true,
                LinkTarget::Page { index, .. } => index < pages,
            })
    }

    /// The end of the character with a box at `index`.
    pub fn char_end(&self, index: usize) -> usize {
        let start = self.chars[index].start;
        let next = self.chars.get(index + 1);
        let next = next.map_or(self.text.len(), |next| next.start);
        self.text[start..next]
            .trim_end_matches([' ', '\n'])
            .len()
            .max(1)
            + start
    }

    /// The offset between two characters that is nearest to a place.
    pub fn offset_at(&self, x: f32, y: f32) -> usize {
        let distance = |bounds: &Rect| {
            let across = (bounds.left - x).max(x - bounds.right).max(0.);
            let down = (bounds.top - y).max(y - bounds.bottom).max(0.);
            // A line is chosen by its height before a character in it.
            down * 8. + across
        };
        let nearest = self
            .chars
            .iter()
            .enumerate()
            .min_by(|(_, one), (_, other)| {
                distance(&one.bounds).total_cmp(&distance(&other.bounds))
            });
        nearest.map_or(0, |(index, char)| {
            if x > (char.bounds.left + char.bounds.right) / 2. {
                self.char_end(index)
            } else {
                char.start
            }
        })
    }

    /// The boxes of a range of the text, one for each line.
    pub fn bounds_of(&self, range: &Range<usize>) -> Vec<Rect> {
        let first = self.chars.partition_point(|char| char.start < range.start);
        let chars = self.chars[first..].iter();
        let chars = chars.take_while(|char| char.start < range.end);
        let mut lines: Vec<Rect> = Vec::new();
        for char in chars {
            match lines.last_mut() {
                Some(line) if line.is_beside(&char.bounds) && char.bounds.left >= line.left => {
                    *line = line.union(&char.bounds);
                }
                _ => lines.push(char.bounds),
            }
        }
        lines
    }

    /// The word around an offset.
    pub fn word_at(&self, offset: usize) -> Range<usize> {
        let is_part = |character: char| character.is_alphanumeric() || character == '_';
        let (before, after) = self.text.split_at(offset.min(self.text.len()));
        let start = before.trim_end_matches(is_part).len();
        let end = self.text.len() - after.trim_start_matches(is_part).len();
        start..end
    }
}
