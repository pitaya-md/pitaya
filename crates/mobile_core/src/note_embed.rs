use formula::{Display, Paint, Segment};
use note_text::InlineElement;
use parking_lot::Mutex;
use rustc_hash::FxHashMap;

use crate::{
    NoteTable,
    note_icon::{IconStep, curve},
    note_look::{LineLayer, NoteLook, Styles, TextKey, argb},
};

/// What the source calls a drawing that cannot show.
const DRAWING: &str = "Drawing";

/// What shows in place of a part of the source.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct NoteEmbed {
    /// For a card, when there is nothing to draw.
    pub label: String,
    pub content: EmbedContent,
}

#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum EmbedContent {
    /// A note that is shown in another, as a card.
    Note,
    Picture {
        /// The web address, or what [`OpenVault::find_picture`] takes.
        ///
        /// [`OpenVault::find_picture`]: crate::OpenVault::find_picture
        name: String,
        /// As the source gives them.
        width: Option<u32>,
        height: Option<u32>,
    },
    Formula {
        formula: NoteFormula,
    },
    Drawing {
        /// What [`SvgPicture::drawing`] takes.
        ///
        /// [`SvgPicture::drawing`]: crate::SvgPicture::drawing
        source: String,
    },
    Table {
        table: NoteTable,
    },
}

/// A formula in the size and the colors of the text around it. Its shapes begin at the left end of
/// the baseline, and `y` grows downwards.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct NoteFormula {
    pub width: f32,
    pub ascent: f32,
    pub descent: f32,
    /// It has lines of its own, and stands in the middle of them.
    pub is_block: bool,
    /// Of the text around it, for [`NoteLook::text_styles`].
    pub text_style: u32,
    /// Of a row with only that text.
    pub row_height: f32,
    pub shapes: Vec<NoteShape>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct NoteShape {
    pub steps: Vec<IconStep>,
    /// The width of its lines. `None` for a shape that is filled.
    pub stroke: Option<f32>,
    pub color: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum EmbedKey {
    Note(String),
    Picture {
        name: String,
        alt: String,
        size: Option<(u32, Option<u32>)>,
    },
    Formula(FormulaKey),
    Drawing(String),
    Table(NoteTable),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct FormulaKey {
    pub source: String,
    pub display: Display,
    /// The text around it.
    pub lines: Vec<LineLayer>,
}

pub(crate) struct Embeds {
    styles: Mutex<Styles<EmbedKey, NoteEmbed>>,
    /// The ones that cannot be drawn have no number.
    formulas: Mutex<FxHashMap<FormulaKey, Option<u32>>>,
}

impl Embeds {
    pub fn new() -> Self {
        Self {
            styles: Styles::new(),
            formulas: Mutex::default(),
        }
    }
}

#[uniffi::export]
impl NoteLook {
    /// Like [`Self::text_styles`], for what shows in place of the source.
    pub fn embeds(&self, first: u32) -> Vec<NoteEmbed> {
        self.embeds.styles.lock().after(first)
    }
}

impl NoteLook {
    pub(crate) fn embed_number(&self, element: InlineElement) -> u32 {
        let key = match element {
            InlineElement::Note(label) => EmbedKey::Note(label),
            InlineElement::Image(image) => EmbedKey::Picture {
                name: image.destination,
                alt: image.alt,
                size: image.size,
            },
        };
        self.embeds.styles.lock().number(key, |key| match key {
            EmbedKey::Picture { name, alt, size } => {
                let (width, height) = size.unzip();
                NoteEmbed {
                    label: if alt.is_empty() { name } else { alt }.clone(),
                    content: EmbedContent::Picture {
                        name: name.clone(),
                        width,
                        height: height.flatten(),
                    },
                }
            }
            EmbedKey::Note(label) => NoteEmbed {
                label: label.clone(),
                content: EmbedContent::Note,
            },
            EmbedKey::Formula(_) | EmbedKey::Drawing(_) | EmbedKey::Table(_) => {
                unreachable!("made from an element")
            }
        })
    }

    pub(crate) fn drawing_number(&self, source: String) -> u32 {
        let content = EmbedContent::Drawing {
            source: source.clone(),
        };
        let key = EmbedKey::Drawing(source);
        self.embeds.styles.lock().number(key, |_| NoteEmbed {
            label: DRAWING.to_owned(),
            content,
        })
    }

    pub(crate) fn table_number(&self, table: NoteTable) -> u32 {
        let key = EmbedKey::Table(table.clone());
        self.embeds.styles.lock().number(key, |_| NoteEmbed {
            label: String::new(),
            content: EmbedContent::Table { table },
        })
    }

    /// `None` for a formula that cannot be drawn.
    pub(crate) fn formula_number(&self, key: FormulaKey) -> Option<u32> {
        if let Some(known) = self.embeds.formulas.lock().get(&key) {
            return *known;
        }
        let number = self.formula(&key).map(|formula| {
            let embed = NoteEmbed {
                label: key.source.clone(),
                content: EmbedContent::Formula { formula },
            };
            let mut styles = self.embeds.styles.lock();
            styles.number(EmbedKey::Formula(key.clone()), |_| embed)
        });
        self.embeds.formulas.lock().insert(key, number);
        number
    }

    fn formula(&self, key: &FormulaKey) -> Option<NoteFormula> {
        let formula = formula::draw(&key.source, key.display).ok()?;
        let (size, color, row_height) = self.plain_text(&key.lines);
        let length = |length: f64| length as f32 * size;
        let shapes = formula.shapes.iter().map(|shape| NoteShape {
            steps: steps(&shape.path, size),
            stroke: match shape.paint {
                Paint::Fill => None,
                Paint::Stroke(width) => Some(length(width)),
            },
            color: argb(shape.color.unwrap_or(color)),
        });
        Some(NoteFormula {
            width: length(formula.width),
            ascent: length(formula.ascent),
            descent: length(formula.descent),
            is_block: key.display == Display::Block,
            text_style: self.text_number(TextKey {
                lines: key.lines.clone(),
                marks: Vec::new(),
            }),
            row_height,
            shapes: shapes.collect(),
        })
    }
}

fn steps(path: &[Segment], size: f32) -> Vec<IconStep> {
    let point = |[x, y]: [f64; 2]| (x as f32 * size, y as f32 * size);
    let mut at = (0., 0.);
    let steps = path.iter().map(|segment| match *segment {
        Segment::Move(to) => {
            at = point(to);
            IconStep::Move { x: at.0, y: at.1 }
        }
        Segment::Line(to) => {
            at = point(to);
            IconStep::Line { x: at.0, y: at.1 }
        }
        Segment::Quadratic(middle, to) => {
            let from = std::mem::replace(&mut at, point(to));
            curve(from, point(middle), at)
        }
        Segment::Cubic(first, second, to) => {
            at = point(to);
            let ((x1, y1), (x2, y2)) = (point(first), point(second));
            IconStep::Curve {
                x1,
                y1,
                x2,
                y2,
                x: at.0,
                y: at.1,
            }
        }
        Segment::Close => IconStep::Close,
    });
    steps.collect()
}
