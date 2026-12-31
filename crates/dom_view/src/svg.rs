//! Writes an `<svg>` of the document as a file for the renderer of SVG, with the paint that the
//! style sheets give its shapes.

use std::{fmt::Write, sync::Arc};

use css::{Color, FromCss, Longhand};
use gpui::Hsla;
use picture_limits::check_svg;
use plugin_host::dom::{NodeId, NodeKind};

use crate::{
    Unsupported,
    document::PluginDocument,
    style::{BoxStyle, Display, ShapePaint},
};

const MAX_DEPTH: usize = 64;

#[derive(Clone, Debug)]
pub(crate) struct SvgSource {
    pub(crate) bytes: Arc<[u8]>,
    pub(crate) paint: SvgPaint,
}

/// GPUI draws what has one color sharp at any scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum SvgPaint {
    /// The color of the text around it.
    Text,
    One(Hsla),
    Many,
}

/// The width and the height that an `<svg>` has by itself.
pub(crate) fn natural_size(document: &PluginDocument, node: NodeId) -> (f32, f32) {
    let ratio = document
        .document()
        .element(node)
        .and_then(|element| element.attribute("viewBox"))
        .and_then(|view_box| {
            let mut numbers = view_box
                .split([' ', ','])
                .filter(|part| !part.is_empty())
                .map(str::parse::<f32>);
            let (width, height) = (numbers.nth(2)?.ok()?, numbers.next()?.ok()?);
            (width > 0.0 && height > 0.0).then(|| width / height)
        });
    match ratio {
        Some(ratio) => (300.0, 300.0 / ratio),
        None => (300.0, 150.0),
    }
}

struct Writer<'a> {
    document: &'a mut PluginDocument,
    text: String,
    paints: Vec<Color>,
    has_images: bool,
}

pub(crate) fn write(document: &mut PluginDocument, node: NodeId) -> SvgSource {
    let mut writer = Writer {
        document,
        text: String::new(),
        paints: Vec::new(),
        has_images: false,
    };
    writer.element(node, 0, false);
    let paint = match writer.paints.as_slice() {
        [only] if !writer.has_images => SvgPaint::One(ui::hsla(*only)),
        _ => SvgPaint::Many,
    };
    // Other addresses are left out, so only pictures inside of the text can be too large.
    if writer.text.contains("=\"data:")
        && let Err(refused) = check_svg(writer.text.as_bytes())
    {
        log::warn!("an SVG of a plugin is not drawn: {refused}");
        writer.text = r#"<svg xmlns="http://www.w3.org/2000/svg" width="1" height="1"/>"#.into();
    }
    SvgSource {
        bytes: writer.text.into_bytes().into(),
        paint,
    }
}

impl Writer<'_> {
    fn element(&mut self, node: NodeId, depth: usize, is_filled: bool) {
        let Some(styles) = self.document.style(node) else {
            return;
        };
        let style = &styles.own;
        if style.display == Display::None || depth > MAX_DEPTH {
            return;
        }
        let Some(element) = self.document.document().element(node) else {
            return;
        };
        let (tag, attributes) = (element.tag.clone(), element.attributes.clone());
        let children = element.children.clone();
        match &*tag {
            "script" | "style" | "title" | "desc" => return,
            "foreignObject" | "animate" | "animateTransform" => {
                let name = tag.to_string().into();
                return self.document.report(Unsupported::Element(name));
            }
            _ => {}
        }
        let tag = if &*tag == "a" { "g" } else { &*tag };
        self.has_images |= tag == "image";
        let _ = write!(self.text, "<{tag}");
        if depth == 0 {
            self.text.push_str(
                r#" xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink""#,
            );
        }
        let mut has_fill = is_filled || style.shape.fill.is_some();
        for (name, value) in &attributes {
            if is_left_out(name, value) {
                continue;
            }
            let is_styled = match &**name {
                "fill" => style.shape.fill.is_some(),
                "stroke" => style.shape.stroke.is_some(),
                "stroke-width" => style.shape.stroke_width.is_some(),
                "fill-opacity" => style.shape.fill_opacity.is_some(),
                "stroke-opacity" => style.shape.stroke_opacity.is_some(),
                "text-anchor" => style.shape.text_anchor.is_some(),
                _ => false,
            };
            if is_styled {
                continue;
            }
            let is_paint = matches!(&**name, "fill" | "stroke" | "stop-color" | "flood-color");
            if is_paint {
                has_fill |= &**name == "fill";
                self.paint(name, value, style);
            } else {
                self.attribute(name, value);
            }
        }
        self.shape_style(style);
        let is_shape = matches!(
            tag,
            "path" | "circle" | "ellipse" | "rect" | "polygon" | "polyline" | "text" | "use"
        );
        if is_shape && !has_fill {
            // The renderer would use black, which is what SVG says too.
            self.note(Color::BLACK);
        }
        if style.opacity < 1.0 && depth > 0 {
            self.attribute("opacity", &style.opacity.to_string());
        }
        if matches!(tag, "text" | "tspan") {
            self.attribute("font-size", &style.text.font_size.to_string());
            self.attribute("font-family", &style.text.font.family);
            self.attribute("font-weight", &style.text.font.weight.0.to_string());
        }
        self.text.push('>');
        for child in children {
            match self.document.document().get(child).map(|node| &node.kind) {
                Some(NodeKind::Text(text)) => {
                    let text = text.clone();
                    escape(&mut self.text, &text);
                }
                Some(NodeKind::Element(_)) => self.element(child, depth + 1, has_fill),
                None => {}
            }
        }
        let _ = write!(self.text, "</{tag}>");
    }

    fn note(&mut self, color: Color) {
        if !self.paints.contains(&color) {
            self.paints.push(color);
        }
    }

    fn shape_style(&mut self, style: &BoxStyle) {
        for (name, paint) in [("fill", style.shape.fill), ("stroke", style.shape.stroke)] {
            match paint {
                Some(ShapePaint::None) => self.attribute(name, "none"),
                Some(ShapePaint::Color(color)) => {
                    self.note(color);
                    self.attribute(name, &color.to_string());
                }
                None => {}
            }
        }
        for (name, number) in [
            ("stroke-width", style.shape.stroke_width),
            ("fill-opacity", style.shape.fill_opacity),
            ("stroke-opacity", style.shape.stroke_opacity),
        ] {
            if let Some(number) = number {
                self.attribute(name, &number.to_string());
            }
        }
        if let Some(anchor) = style.shape.text_anchor {
            self.attribute("text-anchor", anchor);
        }
    }

    fn paint(&mut self, name: &str, value: &str, style: &BoxStyle) {
        let trimmed = value.trim();
        if trimmed.eq_ignore_ascii_case("none") || trimmed.eq_ignore_ascii_case("transparent") {
            return self.attribute(name, "none");
        }
        if trimmed == "inherit" || trimmed == "context-fill" {
            return;
        }
        if trimmed.starts_with("url(") {
            // A gradient or a pattern, whose colors are noted where it is defined.
            self.has_images = true;
            return self.attribute(name, value);
        }
        let color = if trimmed.eq_ignore_ascii_case("currentcolor") {
            Some(style.css_color)
        } else {
            Color::from_css(trimmed, &self.document.environment())
        };
        match color {
            Some(color) => {
                self.note(color);
                self.attribute(name, &color.to_string());
            }
            None => {
                let property = match name {
                    "stroke" => Longhand::Stroke,
                    _ => Longhand::Fill,
                };
                self.document.report(Unsupported::Value {
                    property: property.name().into(),
                    value: value.to_owned().into(),
                });
            }
        }
    }

    fn attribute(&mut self, name: &str, value: &str) {
        let _ = write!(self.text, " {name}=\"");
        escape(&mut self.text, value);
        self.text.push('"');
    }
}

/// Leaves out what is for the document, and what would make the renderer read a file.
fn is_left_out(name: &str, value: &str) -> bool {
    let is_reference = matches!(name, "href" | "xlink:href" | "src");
    let is_name = name
        .chars()
        .all(|character| character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | ':'));
    !is_name
        || matches!(name, "class" | "style" | "xmlns")
        || name.starts_with("xmlns:")
        || name.starts_with("on")
        || name.starts_with("data-")
        || (is_reference && !value.starts_with('#') && !value.starts_with("data:"))
}

fn escape(text: &mut String, value: &str) {
    for character in value.chars() {
        match character {
            '&' => text.push_str("&amp;"),
            '<' => text.push_str("&lt;"),
            '>' => text.push_str("&gt;"),
            '"' => text.push_str("&quot;"),
            _ => text.push(character),
        }
    }
}
