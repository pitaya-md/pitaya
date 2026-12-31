//! What a drawing is made of, for whoever has to name it.

use std::collections::HashMap;

use crate::{
    change::bound_to,
    scene::{Element, Shape},
    sheet::Sheet,
    svg::name_area,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PartKind {
    Rectangle,
    Diamond,
    Ellipse,
    Line,
    Arrow,
    Freehand,
    Text,
    Picture,
    Frame,
    WebPage,
}

/// An element together with the text inside of it.
#[derive(Clone, Debug, PartialEq)]
pub struct Described<'a> {
    pub id: &'a str,
    pub kind: PartKind,
    /// Its text, or the name of a frame.
    pub text: Option<&'a str>,
    /// The ids of the shapes where an arrow starts and ends.
    pub ends: [Option<&'a str>; 2],
    pub is_locked: bool,
    /// Left, top, right and bottom. For a frame, those of its name.
    pub area: [f64; 4],
}

fn kind(shape: &Shape) -> PartKind {
    match shape {
        Shape::Rectangle => PartKind::Rectangle,
        Shape::Diamond => PartKind::Diamond,
        Shape::Ellipse => PartKind::Ellipse,
        Shape::Line(_) => PartKind::Line,
        Shape::Arrow(_) => PartKind::Arrow,
        Shape::Freedraw(_) => PartKind::Freehand,
        Shape::Text(_) => PartKind::Text,
        Shape::Image { .. } => PartKind::Picture,
        Shape::Frame { .. } => PartKind::Frame,
        Shape::Embeddable => PartKind::WebPage,
    }
}

fn container(element: &Element) -> Option<&str> {
    match &element.shape {
        Shape::Text(text) => text.container_id.as_deref(),
        _ => None,
    }
}

impl Sheet {
    /// All that shows, from the back to the front. Text inside of a shape is told with the shape.
    pub fn described(&self) -> Vec<Described<'_>> {
        let shown = || self.elements().filter(|element| element.is_shown());
        let holders = shown().filter(|element| container(element).is_none());
        let mut texts: HashMap<&str, Option<&str>> =
            holders.map(|element| (element.id.as_str(), None)).collect();
        for element in shown() {
            if let Shape::Text(text) = &element.shape
                && let Some(inside) = container(element).and_then(|id| texts.get_mut(id))
            {
                *inside = Some(text.original());
            }
        }
        let is_apart =
            |element: &Element| !container(element).is_some_and(|id| texts.contains_key(id));
        let parts = shown().filter(|element| is_apart(element)).map(|element| {
            let text = match &element.shape {
                Shape::Text(text) => Some(text.original()),
                Shape::Frame { name } => name.as_deref(),
                _ => texts.get(element.id.as_str()).copied().flatten(),
            };
            Described {
                id: &element.id,
                kind: kind(&element.shape),
                text: text.filter(|text| !text.trim().is_empty()),
                ends: match &element.shape {
                    Shape::Arrow(line) => [&line.start_binding, &line.end_binding].map(bound_to),
                    _ => [None, None],
                },
                is_locked: element.locked,
                area: match &element.shape {
                    Shape::Frame { .. } => name_area(element),
                    _ => element.bounds(),
                },
            }
        });
        parts.collect()
    }
}
