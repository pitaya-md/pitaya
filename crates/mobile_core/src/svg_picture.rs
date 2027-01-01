use std::{io::Cursor, sync::Mutex};

use image::ImageReader;
use resvg::tiny_skia::{Pixmap, Transform};
use system_fonts::system_fonts;
use usvg::{ImageHrefResolver, ImageKind, Options, Tree};

use crate::{CoreError, Problem};

/// What every graphics chip can hold.
const MOST_SIDE: f32 = 8_192.;
/// One of this many takes 64 MB.
const MOST_PIXELS: f32 = 16_000_000.;
/// Of all pictures inside of an SVG together.
const MOST_PIXELS_INSIDE: u64 = 120_000_000;

/// A picture without pixels of its own, which can be drawn in any size.
#[derive(Debug, uniffi::Object)]
pub struct SvgPicture {
    tree: Tree,
}

impl PartialEq for SvgPicture {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}

#[derive(uniffi::Record)]
pub struct SvgPixels {
    pub width: u32,
    pub height: u32,
    /// Red, green, blue and alpha of each pixel, where alpha is already in the other three.
    pub bytes: Vec<u8>,
}

#[uniffi::export]
impl SvgPicture {
    /// Takes the text of an SVG. Files that it names stay out of the picture.
    #[uniffi::constructor]
    pub fn read(svg: Vec<u8>) -> Result<Self, CoreError> {
        let left = Mutex::new(MOST_PIXELS_INSIDE);
        let resolve = ImageHrefResolver::default_data_resolver();
        let options = Options {
            fontdb: system_fonts(),
            image_href_resolver: ImageHrefResolver {
                resolve_string: Box::new(|_, _| None),
                resolve_data: Box::new(move |kind, data, options| {
                    resolve(kind, data, options).filter(|picture| {
                        let mut left = left.lock().unwrap_or_else(|left| left.into_inner());
                        let rest = left.checked_sub(pixels_of(picture));
                        *left = rest.unwrap_or(*left);
                        rest.is_some()
                    })
                }),
            },
            ..Options::default()
        };
        let tree = Tree::from_data(&svg, &options);
        let tree = tree.map_err(|error| CoreError::new(Problem::Other, &error))?;
        Ok(Self { tree })
    }

    /// Takes the text of a block with a drawing.
    #[uniffi::constructor]
    pub fn drawing(source: &str) -> Result<Self, CoreError> {
        let drawing = drawing::Drawing::parse(source);
        let drawing = drawing.map_err(|error| CoreError::new(Problem::Other, &error))?;
        let svg = drawing.to_svg().ok_or_else(|| CoreError::Failed {
            problem: Problem::Missing,
            reason: "The drawing is empty".into(),
        })?;
        Self::read(svg.markup.into_bytes())
    }

    pub fn width(&self) -> f32 {
        self.tree.size().width()
    }

    pub fn height(&self) -> f32 {
        self.tree.size().height()
    }

    /// Draws the picture `width` pixels wide, or smaller when it would take too much memory.
    pub fn pixels(&self, width: u32) -> Option<SvgPixels> {
        let size = self.tree.size();
        let wanted = width.max(1) as f32 / size.width();
        let scale = wanted
            .min(MOST_SIDE / size.width().max(size.height()))
            .min((MOST_PIXELS / (size.width() * size.height())).sqrt());
        let side = |length: f32| (length * scale).ceil().max(1.) as u32;
        let mut pixels = Pixmap::new(side(size.width()), side(size.height()))?;
        let transform = Transform::from_scale(scale, scale);
        resvg::render(&self.tree, transform, &mut pixels.as_mut());
        Some(SvgPixels {
            width: pixels.width(),
            height: pixels.height(),
            bytes: pixels.take(),
        })
    }
}

/// An SVG inside of another was read with the same limit.
fn pixels_of(picture: &ImageKind) -> u64 {
    let (ImageKind::JPEG(bytes)
    | ImageKind::PNG(bytes)
    | ImageKind::GIF(bytes)
    | ImageKind::WEBP(bytes)) = picture
    else {
        return 0;
    };
    let reader = ImageReader::new(Cursor::new(bytes.as_slice())).with_guessed_format();
    let size = reader.map(ImageReader::into_dimensions);
    match size {
        Ok(Ok((width, height))) => u64::from(width) * u64::from(height),
        _ => u64::MAX,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_never_shows_a_file_or_takes_all_the_memory() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("secret.svg");
        let red = "<rect width='100%' height='100%' fill='red'/></svg>";
        let svg = "<svg xmlns='http://www.w3.org/2000/svg'";
        std::fs::write(&file, format!("{svg} width='9' height='9'>{red}")).unwrap();
        let naming = format!(
            "{svg} width='9' height='9'><image href='{}' width='9' height='9'/></svg>",
            file.display()
        );
        let drawn = SvgPicture::read(naming.into_bytes()).unwrap();
        assert!(drawn.pixels(9).unwrap().bytes.iter().all(|part| *part == 0));

        let huge = format!("{svg} width='900000' height='900000'>{red}");
        let drawn = SvgPicture::read(huge.into_bytes()).unwrap();
        let drawn = drawn.pixels(u32::MAX).unwrap();
        assert!(drawn.width <= 4_001 && drawn.height <= 4_001);
    }
}
