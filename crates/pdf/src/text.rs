use crate::{
    draw::Drawer,
    links::Destinations,
    page::{CharBox, PageText, Rect},
};
use hayro::{
    hayro_interpret::{
        BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image, ImageDrawProps,
        InterpreterCache, SoftMask,
        font::{Glyph, GlyphId, GlyphRun},
        hayro_cmap::BfString,
        interpret_page,
        util::TransformExt,
    },
    hayro_syntax::page::Page,
    kurbo::{Affine, BezPath, Rect as Area},
};

/// How far a character reaches below and above its line, in parts of its size.
const DESCENT: f64 = -0.2;
const ASCENT: f64 = 0.8;
/// How many units of a glyph its size has.
const UNITS: f64 = 1000.;
/// A gap wider than this part of the size of the text is a blank.
const BLANK: f32 = 0.2;

pub(crate) fn read<'a>(
    page: &'a Page<'a>,
    drawer: &Drawer<'a>,
    destinations: &Destinations,
) -> PageText {
    let (width, height) = page.render_dimensions();
    let transform = page.initial_transform(true).to_kurbo();
    let cache = InterpreterCache::new();
    let mut context = Context::new(
        transform,
        Area::new(0., 0., f64::from(width), f64::from(height)),
        &cache,
        page.xref(),
        drawer.settings.clone(),
    );
    let mut collector = Collector::default();
    interpret_page(page, &mut context, &mut collector);
    PageText {
        links: destinations.links_of(page, transform),
        ..collector.0
    }
}

pub(crate) fn rect(area: Area) -> Rect {
    Rect {
        left: area.x0 as f32,
        top: area.y0 as f32,
        right: area.x1 as f32,
        bottom: area.y1 as f32,
    }
}

/// Takes the characters of a page and draws nothing.
#[derive(Default)]
struct Collector(PageText);

impl Collector {
    fn add(&mut self, glyph: &Glyph, transform: Affine) {
        let character = match glyph.as_unicode() {
            Some(BfString::Char(character)) => character.to_string(),
            Some(BfString::String(characters)) => characters,
            None => return,
        };
        let character = character.replace(|character: char| character.is_control(), "");
        let (advance, is_missing) = match glyph {
            Glyph::Outline(glyph) => (glyph.advance_width(), glyph.glyph_id() == GlyphId::NOTDEF),
            Glyph::Type3(glyph) => (glyph.advance_width(), false),
        };
        if character.is_empty() {
            return;
        }
        let is_blank = character.trim().is_empty();
        self.0.has_missing |= is_missing && !is_blank;
        let advance = f64::from(advance.unwrap_or(UNITS as f32 / 2.));
        let area = Area::new(0., DESCENT * UNITS, advance, ASCENT * UNITS);
        let bounds = rect(transform.transform_rect_bbox(area));
        if ![bounds.left, bounds.top, bounds.right, bounds.bottom]
            .iter()
            .all(|side| side.is_finite())
        {
            return;
        }
        if let Some(last) = self.0.chars.last() {
            let near = |one: f32, other: f32| (one - other).abs() < bounds.height() / 10.;
            let is_drawn_twice = near(last.bounds.left, bounds.left)
                && near(last.bounds.top, bounds.top)
                && self.0.text[last.start..] == character;
            if is_drawn_twice {
                return;
            }
            let is_after = self.0.text.ends_with([' ', '\n']);
            let gap = bounds.left - last.bounds.right;
            if !last.bounds.is_beside(&bounds) || gap < -bounds.height() {
                self.0
                    .text
                    .truncate(self.0.text.trim_end_matches(' ').len());
                while self
                    .0
                    .chars
                    .last()
                    .is_some_and(|last| last.start >= self.0.text.len())
                {
                    self.0.chars.pop();
                }
                if !self.0.text.is_empty() && !self.0.text.ends_with('\n') {
                    self.0.text.push('\n');
                }
            } else if gap > bounds.height() * BLANK && !is_after && !is_blank {
                self.0.text.push(' ');
            }
        }
        let start = self.0.text.len();
        self.0.chars.push(CharBox { start, bounds });
        self.0.text.push_str(&character);
    }
}

impl<'a> Device<'a> for Collector {
    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, 'a>, props: DrawProps<'a>, _: &DrawMode) {
        for glyph in run.glyphs() {
            self.add(glyph, props.transform * glyph.transform());
        }
    }

    fn draw_path(&mut self, _: &BezPath, _: DrawProps<'a>, _: &DrawMode) {}
    fn push_clip_path(&mut self, _: &ClipPath) {}
    fn push_transparency_group(
        &mut self,
        _: f32,
        _: Option<SoftMask<'a>>,
        _: BlendMode,
        _: bool,
        _: bool,
    ) {
    }
    fn draw_image(&mut self, _: Image<'a, '_>, _: ImageDrawProps<'a>) {}
    fn pop_clip(&mut self) {}
    fn pop_transparency_group(&mut self) {}
}
