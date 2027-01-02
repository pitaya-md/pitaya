use language::tr;
use std::{
    fs,
    io::{self, Cursor},
    path::Path,
    sync::Arc,
};

use gpui::{DevicePixels, RenderImage, SvgRenderer, SvgSize, size};
use image::{
    DynamicImage, Frame, ImageDecoder, ImageError, ImageReader, RgbaImage, imageops,
    metadata::Orientation,
};
use picture_limits::check_svg;

use crate::{Fit, Place};

const MOST_FILE_BYTES: u64 = 64 * 1024 * 1024;
const MOST_SVG_BYTES: u64 = 8 * 1024 * 1024;
/// Enough for a photo of 80 megapixels.
const MOST_DECODED_BYTES: u64 = 256 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum PictureError {
    #[error("{}", tr!("it is no file"))]
    NotAFile,
    #[error("{}", tr!("it is too large"))]
    TooLarge,
    #[error(transparent)]
    Read(#[from] io::Error),
    #[error(transparent)]
    Decode(#[from] ImageError),
    #[error("{}", tr!("it is no picture: {reason}", reason = .0))]
    Svg(String),
}

/// Reads a picture and makes it as large as its place needs. The size in the header is checked
/// before anything is decoded.
pub(crate) fn read(
    location: &Path,
    place: Place,
    svg: &SvgRenderer,
) -> Result<Arc<RenderImage>, PictureError> {
    let file = fs::metadata(location)?;
    if !file.is_file() {
        return Err(PictureError::NotAFile);
    }
    if file.len() > MOST_FILE_BYTES {
        return Err(PictureError::TooLarge);
    }
    let room = Room::new(place);
    let bytes = fs::read(location)?;
    let reader = ImageReader::new(Cursor::new(&bytes[..])).with_guessed_format()?;
    let pixels = match reader.format() {
        Some(_) => read_pixels(reader.into_decoder()?, room)?,
        None if file.len() > MOST_SVG_BYTES => return Err(PictureError::TooLarge),
        None => read_svg(&bytes, room, svg)?,
    };
    Ok(Arc::new(RenderImage::new(vec![Frame::new(pixels)])))
}

#[derive(Clone, Copy)]
struct Room {
    width: u32,
    height: u32,
    fit: Fit,
}

impl Room {
    fn new(Place { size, fit }: Place) -> Self {
        let side = |side: DevicePixels| u32::try_from(side.0).unwrap_or(0).max(1);
        Self {
            width: side(size.width),
            height: side(size.height),
            fit,
        }
    }

    fn turned(self) -> Self {
        Self {
            width: self.height,
            height: self.width,
            ..self
        }
    }

    /// How much a picture has to grow to fit the room.
    fn scale(self, width: u32, height: u32) -> f64 {
        let across = f64::from(self.width) / f64::from(width.max(1));
        let down = f64::from(self.height) / f64::from(height.max(1));
        match self.fit {
            Fit::Cover => across.max(down),
            Fit::Whole => across.min(down),
        }
    }
}

fn scaled(side: u32, scale: f64) -> u32 {
    ((f64::from(side) * scale).round() as u32).max(1)
}

/// The pixels in the order that GPUI has them: blue, green, red, alpha.
fn read_pixels(mut decoder: impl ImageDecoder, room: Room) -> Result<RgbaImage, PictureError> {
    if decoder.total_bytes() > MOST_DECODED_BYTES {
        return Err(PictureError::TooLarge);
    }
    let orientation = decoder.orientation()?;
    let is_turned = matches!(
        orientation,
        Orientation::Rotate90
            | Orientation::Rotate270
            | Orientation::Rotate90FlipH
            | Orientation::Rotate270FlipH
    );
    let room = if is_turned { room.turned() } else { room };
    let full = DynamicImage::from_decoder(decoder)?;
    let (width, height) = (full.width(), full.height());
    let scale = room.scale(width, height);
    let small = match scale < 1. {
        true => full.thumbnail_exact(scaled(width, scale), scaled(height, scale)),
        false => full,
    };
    let mut small = DynamicImage::ImageRgba8(cut(&small.into_rgba8(), room));
    small.apply_orientation(orientation);
    let mut pixels = small.into_rgba8();
    for pixel in pixels.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Ok(pixels)
}

fn read_svg(bytes: &[u8], room: Room, svg: &SvgRenderer) -> Result<RgbaImage, PictureError> {
    let failed = |error: &dyn std::fmt::Display| PictureError::Svg(error.to_string());
    check_svg(bytes).map_err(|error| failed(&error))?;
    let parsed = svg.parse_svg(bytes).map_err(|error| failed(&error))?;
    let draw = |width: u32| {
        let width = DevicePixels(i32::try_from(width).unwrap_or(i32::MAX));
        let drawn = svg.render_parsed(&parsed, SvgSize::Size(size(width, DevicePixels(0))));
        let drawn = drawn.map_err(|error| failed(&error))?;
        let drawn_size = drawn.size(0).map(|side| side.0.unsigned_abs());
        let bytes = drawn.as_bytes(0).unwrap_or_default().to_vec();
        RgbaImage::from_raw(drawn_size.width, drawn_size.height, bytes)
            .ok_or_else(|| failed(&tr!("it has no pixels")))
    };
    let mut drawn = draw(room.width)?;
    let scale = room.scale(drawn.width(), drawn.height());
    if scale > 1. || scale < 1. && room.fit == Fit::Whole {
        drawn = draw(scaled(drawn.width(), scale))?;
    }
    Ok(cut(&drawn, room))
}

/// The middle of a picture, in the proportions of a room that it covers.
fn cut(picture: &RgbaImage, room: Room) -> RgbaImage {
    if room.fit == Fit::Whole {
        return picture.clone();
    }
    let (width, height) = picture.dimensions();
    let scale = room.scale(width, height).max(1.);
    let kept_width = scaled(room.width, 1. / scale).min(width);
    let kept_height = scaled(room.height, 1. / scale).min(height);
    let (left, top) = ((width - kept_width) / 2, (height - kept_height) / 2);
    imageops::crop_imm(picture, left, top, kept_width, kept_height).to_image()
}
