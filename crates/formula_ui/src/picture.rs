use std::sync::Arc;

use css::Color;
use editor::Editor;
use formula::{BLEED, Formula};
use gpui::{
    App, AppContext, Context, DevicePixels, Entity, Hsla, Pixels, RenderImage, Rgba, Size, SvgSize,
    Task, WeakEntity, size,
};

/// Pictures larger than this do not fit on every graphics card.
const LARGEST_SIDE: f32 = 8192.;
/// One image of this many takes 64 MB.
const MOST_PIXELS: f32 = 16_000_000.;
/// A formula shows in few sizes and colors at once. Older ones come from another theme or zoom.
const MOST_IMAGES: usize = 16;

/// How a formula looks in one place, with its bleed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Look {
    /// The size of the text around it.
    pub text_size: Pixels,
    pub color: Hsla,
    pub pixels: Size<DevicePixels>,
}

/// A formula with the images it was painted to. Many places in a note can show the same one.
pub(crate) struct Picture {
    formula: Formula,
    images: Vec<(Look, State)>,
}

enum State {
    Painting { _task: Task<()> },
    Ready(Arc<RenderImage>),
    Failed,
}

impl Picture {
    pub fn new(formula: Formula, cx: &mut Context<Self>) -> Self {
        cx.on_release(|this, cx| {
            for (_, state) in this.images.drain(..) {
                drop_image(state, cx);
            }
        })
        .detach();
        Self {
            formula,
            images: Vec::new(),
        }
    }

    pub fn formula(&self) -> &Formula {
        &self.formula
    }

    /// The image for a place. A new one is painted in the background, and the editor shows it later.
    /// Until then the last one in that color stands in, so that nothing blinks while a window
    /// changes its size.
    pub fn image(
        &mut self,
        look: Look,
        editor: &Entity<Editor>,
        cx: &mut Context<Self>,
    ) -> Option<Arc<RenderImage>> {
        let known = self.images.iter().find(|(painted, _)| *painted == look);
        match known {
            Some((_, State::Ready(image))) => return Some(image.clone()),
            Some((_, State::Failed)) => return None,
            Some((_, State::Painting { .. })) => {}
            None => {
                let task = self.paint(look, editor.downgrade(), cx);
                self.images.push((look, State::Painting { _task: task }));
            }
        }
        let last = self.images.iter().rposition(|(painted, state)| {
            painted.color == look.color && matches!(state, State::Ready(_))
        });
        let stand_in = last.and_then(|last| match &self.images[last].1 {
            State::Ready(image) => Some(image.clone()),
            _ => None,
        });
        if self.images.len() > MOST_IMAGES {
            let oldest = usize::from(last == Some(0));
            let (_, oldest) = self.images.remove(oldest);
            drop_image(oldest, cx);
        }
        stand_in
    }

    fn paint(&self, look: Look, editor: WeakEntity<Editor>, cx: &mut Context<Self>) -> Task<()> {
        let renderer = cx.svg_renderer();
        let svg = self.formula.svg(look.text_size.into(), color(look.color));
        let painted = cx.background_spawn(async move {
            let svg = renderer.parse_svg(svg.as_bytes())?;
            renderer.render_parsed(&svg, SvgSize::ExactSize(look.pixels))
        });
        cx.spawn(async move |this, cx| {
            let state = match painted.await {
                Ok(image) => State::Ready(image),
                Err(error) => {
                    log::error!("a formula cannot be painted: {error}");
                    State::Failed
                }
            };
            this.update(cx, |this, _| {
                let mut images = this.images.iter_mut();
                if let Some((_, waiting)) = images.find(|(painted, _)| *painted == look) {
                    *waiting = state;
                }
            })
            .ok();
            editor.update(cx, |_, cx| cx.notify()).ok();
        })
    }
}

fn drop_image(state: State, cx: &mut App) {
    if let State::Ready(image) = state {
        cx.drop_image(image, None);
    }
}

/// The room that a formula takes in a place.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Fitted {
    pub size: Size<Pixels>,
    pub ascent: Pixels,
    /// How far the image goes past each side.
    pub bleed: Pixels,
}

impl Fitted {
    /// As large as text of `text_size` asks for, or smaller when there is less room.
    pub fn new(formula: &Formula, text_size: Pixels, room: Pixels) -> Self {
        let shrink = (room / (text_size * formula.width as f32)).min(1.);
        let em = text_size * shrink;
        Self {
            size: size(em * formula.width as f32, em * formula.height() as f32),
            ascent: em * formula.ascent as f32,
            bleed: em * BLEED as f32,
        }
    }

    pub fn painted(&self) -> Size<Pixels> {
        self.size.map(|side| side + self.bleed * 2.)
    }

    /// `None` when the image would be too large.
    pub fn pixels(&self, scale_factor: f32) -> Option<Size<DevicePixels>> {
        let sides = self.painted().map(|side| {
            let pixels = (f32::from(side) * scale_factor).round();
            pixels.max(1.)
        });
        let fits = sides.width.max(sides.height) <= LARGEST_SIDE
            && sides.width * sides.height <= MOST_PIXELS;
        fits.then(|| sides.map(|side| DevicePixels(side as i32)))
    }
}

fn color(color: Hsla) -> Color {
    let Rgba { r, g, b, a } = color.into();
    Color {
        red: r,
        green: g,
        blue: b,
        alpha: a,
    }
}

#[cfg(test)]
mod tests {
    use formula::{Display, draw};

    use gpui::px;

    use super::*;

    #[test]
    fn no_formula_asks_for_a_huge_image() {
        let pixels = |source: &str| {
            let formula = draw(source, Display::Block).unwrap();
            Fitted::new(&formula, px(16.), px(700.)).pixels(2.)
        };
        let narrow = pixels(r"\rule{0.000001em}{1em}").unwrap();
        assert!(narrow.width.0 < 20 && narrow.height.0 < 60, "{narrow:?}");
        let wide = pixels(r"\rule{1500em}{1em}").unwrap();
        assert!(wide.width.0 <= 1_402, "{wide:?}");
        assert_eq!(pixels(r"\rule{1em}{1500em}"), None);
    }
}
