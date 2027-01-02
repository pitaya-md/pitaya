use std::{
    io::Cursor,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use css::Color;
use formula::{Allowance, Display};
use image::{DynamicImage, ImageDecoder, ImageReader, metadata::Orientation};
use krilla::{
    geom::{Size, Transform},
    image::Image,
    surface::Surface,
};
use krilla_svg::{SurfaceExt, SvgSettings};
use language::tr;
use system_fonts::system_fonts;
use usvg::{ImageHrefResolver, ImageKind, Options, Tree};

use crate::page::{Picture, PictureFormat};

/// Effects of an SVG are drawn as pixels. This keeps a large one from taking all memory.
const MOST_EFFECT_PIXELS: f32 = 4000.;
const EFFECT_SCALE: f32 = 4.;
/// A small file can claim any size. Decoded, one of this many pixels takes 256 MB.
const MOST_PIXELS: u64 = 64_000_000;
const PATIENCE: Duration = Duration::from_secs(30);

/// A picture that can be drawn.
pub(crate) struct Drawing {
    content: Content,
    /// In pixels, as it shows.
    pub size: (f32, f32),
    /// How much of the height is above the line that the words stand on.
    pub ascent: f32,
    /// How far it goes past each side of its size, in the same pixels.
    bleed: f32,
}

enum Content {
    Pixels(Image, Orientation),
    Shapes(Box<Tree>),
}

/// Reads pictures.
pub(crate) struct Gallery {
    formulas: Allowance,
    /// How long it may still take to check the pictures inside of SVG. One small file can be in it
    /// many times.
    checking: Arc<Mutex<Duration>>,
}

impl Gallery {
    pub fn new() -> Self {
        Self {
            formulas: Allowance::default(),
            checking: Arc::new(Mutex::new(PATIENCE)),
        }
    }

    /// Nothing for a picture that is damaged, or whose format has no place in a PDF.
    pub fn read(&mut self, picture: &Picture) -> Option<Drawing> {
        let read = match picture.format {
            PictureFormat::Avif => Err(tr!("AVIF is not supported").to_string()),
            PictureFormat::Svg => self.read_svg(&picture.bytes),
            format => read_pixels(format, &picture.bytes),
        };
        read.inspect_err(|error| log::warn!("a picture is left out of a PDF: {error}"))
            .ok()
    }

    /// Nothing for a formula that cannot be drawn. `size` is that of the text around it, in pixels.
    pub fn draw(
        &mut self,
        source: &str,
        display: Display,
        size: f32,
        color: Color,
    ) -> Option<Drawing> {
        let formula = self.formulas.draw(source, display).ok()?;
        let svg = formula.svg(size.into(), color);
        let drawing = self.read_svg(svg.as_bytes()).ok()?;
        let bleed = formula::BLEED as f32 * size;
        let (width, height) = drawing.size;
        Some(Drawing {
            size: (width - 2. * bleed, height - 2. * bleed),
            bleed,
            ascent: (formula.ascent / formula.height()) as f32,
            ..drawing
        })
    }

    fn read_svg(&mut self, bytes: &[u8]) -> Result<Drawing, String> {
        let has_words = bytes.windows(5).any(|part| part == b"<text");
        let checking = self.checking.clone();
        let resolve = ImageHrefResolver::default_data_resolver();
        let options = Options {
            // An SVG must not bring other files of the device into the PDF.
            image_href_resolver: ImageHrefResolver {
                resolve_string: Box::new(|_, _| None),
                resolve_data: Box::new(move |kind, data, options| {
                    let mut left = checking.lock().ok()?;
                    if left.is_zero() {
                        return None;
                    }
                    let start = Instant::now();
                    let picture = resolve(kind, data, options).filter(can_draw);
                    *left = left.saturating_sub(start.elapsed());
                    picture
                }),
            },
            fontdb: match has_words {
                true => system_fonts(),
                false => Arc::default(),
            },
            ..Options::default()
        };
        let tree = Tree::from_data(bytes, &options).map_err(|error| error.to_string())?;
        let size = tree.size();
        Ok(Drawing {
            size: (size.width(), size.height()),
            ascent: 1.,
            bleed: 0.,
            content: Content::Shapes(Box::new(tree)),
        })
    }
}

/// Holds the pictures in an SVG to the same rules as all others.
fn can_draw(picture: &ImageKind) -> bool {
    let (format, bytes) = match picture {
        ImageKind::JPEG(bytes) => (PictureFormat::Jpeg, bytes),
        ImageKind::PNG(bytes) => (PictureFormat::Png, bytes),
        ImageKind::GIF(bytes) => (PictureFormat::Gif, bytes),
        ImageKind::WEBP(bytes) => (PictureFormat::Webp, bytes),
        ImageKind::SVG(_) => return true,
    };
    let read = read_pixels(format, bytes);
    read.inspect_err(|error| log::warn!("a picture is left out of an SVG: {error}"))
        .is_ok()
}

fn read_pixels(format: PictureFormat, bytes: &[u8]) -> Result<Drawing, String> {
    let failed = |error: image::ImageError| error.to_string();
    let reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format();
    let reader = reader.map_err(|error| error.to_string())?;
    let mut decoder = reader.into_decoder().map_err(failed)?;
    let orientation = decoder.orientation().map_err(failed)?;
    let image = if format == PictureFormat::Jpeg {
        Image::from_jpeg(bytes.to_vec().into(), true)?
    } else {
        let (width, height) = decoder.dimensions();
        if u64::from(width) * u64::from(height) > MOST_PIXELS {
            return Err(tr!("{width} × {height} pixels are too many"));
        }
        // The PDF writer decodes only at the end, where a damaged picture would fail the whole file.
        let pixels = DynamicImage::from_decoder(decoder).map_err(failed)?;
        let data = || bytes.to_vec().into();
        match format {
            PictureFormat::Png => Image::from_png(data(), true)?,
            PictureFormat::Gif => Image::from_gif(data(), true)?,
            PictureFormat::Webp => Image::from_webp(data(), true)?,
            _ => {
                let pixels = pixels.into_rgba8();
                let (width, height) = pixels.dimensions();
                Image::from_rgba8(pixels.into_raw(), width, height)
            }
        }
    };
    let (width, height) = image.size();
    let (width, height) = (width as f32, height as f32);
    Ok(Drawing {
        size: match is_on_its_side(orientation) {
            true => (height, width),
            false => (width, height),
        },
        ascent: 1.,
        bleed: 0.,
        content: Content::Pixels(image, orientation),
    })
}

fn is_on_its_side(orientation: Orientation) -> bool {
    matches!(
        orientation,
        Orientation::Rotate90
            | Orientation::Rotate270
            | Orientation::Rotate90FlipH
            | Orientation::Rotate270FlipH
    )
}

impl Drawing {
    /// Draws the picture from the origin of the surface.
    pub fn paint(&self, (width, height): (f32, f32), surface: &mut Surface<'_>) {
        match &self.content {
            Content::Shapes(tree) => {
                let bleed = self.bleed * width / self.size.0;
                let Some(size) = Size::from_wh(width + 2. * bleed, height + 2. * bleed) else {
                    return;
                };
                let longest = self.size.0.max(self.size.1);
                let settings = SvgSettings {
                    embed_text: true,
                    filter_scale: (MOST_EFFECT_PIXELS / longest).min(EFFECT_SCALE),
                };
                surface.push_transform(&Transform::from_translate(-bleed, -bleed));
                if surface.draw_svg(tree, size, settings).is_none() {
                    log::warn!("an SVG is not complete in a PDF");
                }
                surface.pop();
            }
            Content::Pixels(image, orientation) => {
                let (w, h) = (width, height);
                let [sx, ky, kx, sy, tx, ty] = match orientation {
                    Orientation::NoTransforms => [1., 0., 0., 1., 0., 0.],
                    Orientation::Rotate90 => [0., 1., -1., 0., w, 0.],
                    Orientation::Rotate180 => [-1., 0., 0., -1., w, h],
                    Orientation::Rotate270 => [0., -1., 1., 0., 0., h],
                    Orientation::FlipHorizontal => [-1., 0., 0., 1., w, 0.],
                    Orientation::FlipVertical => [1., 0., 0., -1., 0., h],
                    Orientation::Rotate90FlipH => [0., 1., 1., 0., 0., 0.],
                    Orientation::Rotate270FlipH => [0., -1., -1., 0., w, h],
                };
                let size = match is_on_its_side(*orientation) {
                    true => Size::from_wh(h, w),
                    false => Size::from_wh(w, h),
                };
                if let Some(size) = size {
                    surface.push_transform(&Transform::from_row(sx, ky, kx, sy, tx, ty));
                    surface.draw_image(image.clone(), size);
                    surface.pop();
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_that_claims_too_many_pixels_is_not_decoded() {
        let huge = b"\x89PNG\x0d\x0a\x1a\x0a\x00\x00\x00\x0dIHDR\x00\x00u0\x00\x00u0\x08\x06\x00\x00\x00f'\xf8\xba\x00\x00\x00\x00IDAT5\xaf\x06\x1e";
        let error = read_pixels(PictureFormat::Png, huge).err();
        let expected = "30000 × 30000 pixels are too many";
        assert_eq!(error.as_deref(), Some(expected));
        assert!(!can_draw(&ImageKind::PNG(Arc::new(huge.to_vec()))));
    }
}
