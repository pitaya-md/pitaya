use std::time::{Duration, Instant};

use css::{Color, ColorScheme};
use drawing::Drawing;
use mermaid::{Canceller, Look};
use system_fonts::system_fonts;
use theme::Theme;

use crate::{
    page::{Block, Diagram, DiagramKind, Inline, Picture, PictureFormat, Target},
    read,
    roomy::roomy,
};

/// All diagrams of one file together. What comes after that is not drawn.
const PATIENCE: Duration = Duration::from_secs(30);
const WHITE: Color = Color {
    red: 1.,
    green: 1.,
    blue: 1.,
    alpha: 1.,
};
const MOST_BYTES: usize = 128 * 1024 * 1024;

/// Draws the diagrams of one file.
pub(crate) struct Artist {
    canceller: Canceller,
    /// A pointer, so that a program that never draws Mermaid does not carry the code for it.
    mermaid: Option<fn(&Self, &str) -> Option<Drawn>>,
    look: Look,
    time: Duration,
    bytes: usize,
}

struct Drawn {
    markup: String,
    size: [f64; 2],
    alt: String,
    /// As the author wrote them.
    links: Vec<(String, [f32; 4])>,
}

/// A diagram as a picture, with the parts of it that lead somewhere.
#[derive(Debug, PartialEq)]
pub(crate) struct DrawnDiagram {
    pub picture: Picture,
    pub links: Vec<PictureLink>,
}

#[derive(Debug, PartialEq)]
pub(crate) struct PictureLink {
    pub address: String,
    /// Left, top, right and bottom, in parts of the width and the height of the picture.
    pub area: [f32; 4],
}

impl PictureLink {
    /// Nothing for what a page may not lead to, such as a note, and for an area outside.
    fn new(address: &str, area: [f32; 4]) -> Option<Self> {
        let Target::Address(address) = read::address(address.trim())? else {
            return None;
        };
        let area = area.map(|side| side.clamp(0., 1.));
        let [left, top, right, bottom] = area;
        (left < right && top < bottom).then_some(Self { address, area })
    }
}

impl Artist {
    pub fn new(canceller: Canceller) -> Self {
        Self {
            mermaid: Some(Self::mermaid),
            ..Self::without_mermaid(canceller)
        }
    }

    /// Leaves Mermaid diagrams as their source.
    pub fn without_mermaid(canceller: Canceller) -> Self {
        Self {
            canceller,
            mermaid: None,
            look: Look::of(Theme::builtin(ColorScheme::Light), WHITE),
            time: PATIENCE,
            bytes: MOST_BYTES,
        }
    }

    pub fn is_cancelled(&self) -> bool {
        self.canceller.is_cancelled()
    }

    pub fn draw(&mut self, diagram: &Diagram) -> Option<DrawnDiagram> {
        if self.time.is_zero() || self.is_cancelled() {
            return None;
        }
        let start = Instant::now();
        let drawn = match diagram.kind {
            DiagramKind::Mermaid => self.mermaid.and_then(|draw| draw(self, &diagram.source)),
            DiagramKind::Drawing => self.drawing(&diagram.source),
        };
        self.time = self.time.saturating_sub(start.elapsed());
        let drawn = drawn?;
        self.bytes = self.bytes.checked_sub(drawn.markup.len())?;
        let [width, height] = drawn.size.map(|side| side.ceil().max(1.) as u32);
        let links = drawn.links.iter();
        Some(DrawnDiagram {
            links: links
                .filter_map(|(address, area)| PictureLink::new(address, *area))
                .collect(),
            picture: Picture {
                format: PictureFormat::Svg,
                bytes: drawn.markup.into_bytes(),
                alt: drawn.alt,
                size: Some((width, Some(height))),
            },
        })
    }

    fn mermaid(&self, source: &str) -> Option<Drawn> {
        let canceller = self.canceller.child(self.time);
        let drawn = mermaid::render_with_fonts(source, &self.look, &canceller, system_fonts());
        let drawn = drawn.inspect_err(|error| {
            log::info!("a Mermaid diagram is exported as its source: {error}");
        });
        let svg = drawn.ok()??;
        Some(Drawn {
            markup: svg.markup,
            size: [svg.width, svg.height],
            alt: "Mermaid diagram".to_owned(),
            links: svg
                .links
                .into_iter()
                .map(|it| (it.address, it.area))
                .collect(),
        })
    }

    fn drawing(&self, source: &str) -> Option<Drawn> {
        let end = Instant::now() + self.time;
        let canceller = &self.canceller;
        roomy(|| {
            let drawing = Drawing::parse(source);
            let drawing = drawing.inspect_err(|error| {
                log::warn!("a drawing is left out of an export: {error}");
            });
            let drawing = drawing.ok()?;
            let goes_on = || Instant::now() < end && !canceller.is_cancelled();
            let svg = drawing.to_svg_for_others(goes_on)?;
            Some(Drawn {
                markup: svg.markup,
                size: [svg.width, svg.height],
                alt: name(&drawing),
                links: svg
                    .links
                    .into_iter()
                    .map(|it| (it.address, it.area))
                    .collect(),
            })
        })?
    }
}

/// What shows when there is no picture: the source of a Mermaid diagram, and the name of a drawing.
pub(crate) fn instead(diagram: &Diagram) -> Block {
    match diagram.kind {
        DiagramKind::Mermaid => Block::Code(diagram.source.clone()),
        DiagramKind::Drawing => {
            let drawing = roomy(|| Drawing::parse(&diagram.source).ok()).flatten();
            let name = drawing.map_or_else(|| NAMELESS.to_owned(), |drawing| name(&drawing));
            Block::Paragraph(vec![Inline::Embed(name)])
        }
    }
}

const NAMELESS: &str = "Drawing";

fn name(drawing: &Drawing) -> String {
    match drawing.title.trim() {
        "" => NAMELESS.to_owned(),
        title => title.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diagrams_that_are_too_much_together_or_unwanted_are_not_drawn() {
        let mermaid = Diagram {
            kind: DiagramKind::Mermaid,
            source: "flowchart TD\nA --> B".to_owned(),
        };
        let mut artist = Artist::new(Canceller::default());
        assert!(artist.draw(&mermaid).is_some());
        artist.bytes = 100;
        assert_eq!(artist.draw(&mermaid), None);
        artist.bytes = MOST_BYTES;
        artist.time = Duration::ZERO;
        assert_eq!(artist.draw(&mermaid), None);
        artist.time = PATIENCE;
        artist.canceller.cancel();
        assert_eq!(artist.draw(&mermaid), None);
    }
}
