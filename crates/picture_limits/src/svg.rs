use std::{
    io::Cursor,
    path::Path,
    sync::{Arc, Mutex},
};

use gpui::{App, Asset, RenderImage, SvgRenderer};

use usvg::{Group, ImageHrefResolver, ImageKind, Node, Options, Tree};

use crate::{PictureLimits, Refused, Unshown, measure};

/// The pixels of a drawing. Its lines have no pixels of their own, so a drawing that says it is
/// larger than this is drawn smaller instead of being refused.
const MOST_DRAWN: f32 = 16_000_000.;
/// GPUI draws twice as many pixels to each side as the drawing asks for.
pub const SMOOTHING: f32 = 2.;

/// Draws the text of an SVG within the limits.
#[derive(Clone)]
pub enum SvgLoader {}

impl Asset for SvgLoader {
    type Source = Arc<[u8]>;
    type Output = Result<Arc<RenderImage>, Unshown>;

    fn load(
        svg: Self::Source,
        cx: &mut App,
    ) -> impl Future<Output = Self::Output> + Send + 'static {
        let renderer = cx.svg_renderer();
        async move { draw_svg(&svg, &renderer) }
    }
}

pub(crate) fn draw_svg(bytes: &[u8], renderer: &SvgRenderer) -> Result<Arc<RenderImage>, Unshown> {
    let scale = check_svg(bytes)?;
    let drawn = renderer.render_single_frame(bytes, scale);
    drawn.map_err(|error| Unshown::Other(error.into()))
}

/// The scale, 1 at most, at which GPUI can draw an SVG for an area of this many pixels.
pub fn drawing_scale(width: f32, height: f32) -> f32 {
    let pixels = width * height * SMOOTHING * SMOOTHING;
    (MOST_DRAWN / pixels).sqrt().min(1.)
}

/// Holds the pictures inside of an SVG to [`PictureLimits::OWN`], all of them together, and refuses
/// one that names a file. Tells the scale at which the drawing itself takes no more than it may.
pub fn check_svg(bytes: &[u8]) -> Result<f32, Refused> {
    let problem = Mutex::new(None);
    let refuse = |refused| {
        if let Ok(mut problem) = problem.lock() {
            *problem = Some(refused);
        }
    };
    let left = Mutex::new(PictureLimits::OWN.still);
    let resolve = ImageHrefResolver::default_data_resolver();
    let options = Options {
        image_href_resolver: ImageHrefResolver {
            resolve_string: Box::new(|address, _| {
                if Path::new(address).exists() {
                    refuse(Refused::NamesFile);
                }
                None
            }),
            resolve_data: Box::new(|kind, data, options| {
                let picture = resolve(kind, data, options)?;
                let mut left = left.lock().ok()?;
                if let Err(refused) = take(&picture, &mut left) {
                    refuse(refused);
                }
                None
            }),
        },
        ..Options::default()
    };
    let size = Tree::from_data(bytes, &options)?.size();
    let scale = drawing_scale(size.width(), size.height());
    drop(options);
    match problem.into_inner() {
        Ok(None) => Ok(scale),
        Ok(Some(refused)) => Err(refused),
        Err(_) => Err(Refused::TooLarge),
    }
}

/// Only what is too large counts. A damaged picture stays out of the drawing by itself.
fn take(picture: &ImageKind, left: &mut u64) -> Result<(), Refused> {
    let bytes = match picture {
        ImageKind::JPEG(bytes)
        | ImageKind::PNG(bytes)
        | ImageKind::GIF(bytes)
        | ImageKind::WEBP(bytes) => bytes,
        ImageKind::SVG(tree) => return take_all(tree.root(), left),
    };
    let limits = PictureLimits {
        still: *left,
        ..PictureLimits::OWN
    };
    match measure(Cursor::new(bytes.as_slice()), limits) {
        Ok((_, pixels)) => {
            *left = left.saturating_sub(pixels);
            Ok(())
        }
        Err(Refused::TooLarge) => Err(Refused::TooLarge),
        Err(_) => Ok(()),
    }
}

fn take_all(group: &Group, left: &mut u64) -> Result<(), Refused> {
    let mut taken = Ok(());
    for node in group.children() {
        match node {
            Node::Group(group) => take_all(group, left)?,
            Node::Image(image) => take(image.kind(), left)?,
            Node::Path(_) | Node::Text(_) => {}
        }
        node.subroots(|group| {
            if taken.is_ok() {
                taken = take_all(group, left);
            }
        });
    }
    taken
}
