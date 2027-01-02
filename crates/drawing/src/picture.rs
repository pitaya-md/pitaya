use language::tr;
use std::io::Cursor;

use base64ct::{Base64, Encoding};
use image::{
    DynamicImage, ImageDecoder, ImageEncoder, ImageFormat, ImageReader,
    codecs::{jpeg::JpegEncoder, png::PngEncoder},
    imageops::FilterType,
    metadata::Orientation,
};

use crate::{crop::Crop, shapes::Shapes};

/// A few bytes can say that they are a picture of any size, and showing it takes memory for all of
/// its pixels.
pub(crate) const MOST_PIXELS: u64 = 50_000_000;
/// Excalidraw makes new pictures as small as this, and takes no larger files. All of it goes into
/// the text of the note.
const LONGEST_SIDE: u32 = 1440;
const MOST_BYTES: usize = 4 << 20;
pub(crate) const SVG_KIND: &str = "data:image/svg+xml";
const PART_QUALITY: u8 = 90;
/// A part that reaches less than this into a pixel does not show it.
const NOTHING: f64 = 0.01;

/// Why a file cannot come into a drawing.
#[derive(Debug, thiserror::Error)]
pub enum NotPicture {
    #[error("{}", tr!("only PNG, JPEG, GIF, WebP and SVG pictures can be in a drawing"))]
    OtherKind,
    #[error("{}", tr!("the picture is too large"))]
    TooLarge,
    #[error("{}", tr!("the SVG cannot be read, or needs too much memory"))]
    BrokenSvg,
    #[error("{}", tr!("the picture cannot be read: {error}", error = .0))]
    Broken(#[from] image::ImageError),
}

/// A picture that can come into a drawing, as the drawing stores it.
#[derive(Clone, Debug)]
pub struct Picture {
    pub(crate) address: String,
    pub(crate) mime_type: &'static str,
    pub width: u32,
    pub height: u32,
}

fn name(format: ImageFormat) -> Option<&'static str> {
    match format {
        ImageFormat::Png => Some("image/png"),
        ImageFormat::Jpeg => Some("image/jpeg"),
        ImageFormat::Gif => Some("image/gif"),
        ImageFormat::WebP => Some("image/webp"),
        _ => None,
    }
}

impl Picture {
    /// Reads the bytes of a file. One that is large gets smaller, which can take a second.
    pub fn read(bytes: &[u8]) -> Result<Self, NotPicture> {
        let Ok(format) = image::guess_format(bytes) else {
            return Self::read_svg(bytes);
        };
        let mime_type = name(format).ok_or(NotPicture::OtherKind)?;
        let mut decoder = ImageReader::with_format(Cursor::new(bytes), format).into_decoder()?;
        let (width, height) = decoder.dimensions();
        if u64::from(width) * u64::from(height) > MOST_PIXELS {
            return Err(NotPicture::TooLarge);
        }
        // What draws the picture does not know which way a camera was held.
        let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
        let fits = width.max(height) <= LONGEST_SIDE && bytes.len() <= MOST_BYTES;
        if fits && orientation == Orientation::NoTransforms {
            return Ok(Self::new(bytes, mime_type, width, height));
        }
        let mut image = DynamicImage::from_decoder(decoder)?;
        image.apply_orientation(orientation);
        if width.max(height) > LONGEST_SIDE {
            image = image.resize(LONGEST_SIDE, LONGEST_SIDE, FilterType::Triangle);
        }
        let (format, mime_type) = match format {
            ImageFormat::Jpeg => (ImageFormat::Jpeg, "image/jpeg"),
            _ => (ImageFormat::Png, "image/png"),
        };
        let mut smaller = Vec::new();
        image.write_to(&mut Cursor::new(&mut smaller), format)?;
        if smaller.len() > MOST_BYTES {
            return Err(NotPicture::TooLarge);
        }
        Ok(Self::new(
            &smaller,
            mime_type,
            image.width(),
            image.height(),
        ))
    }

    /// The file stays as it is, also what does not show.
    fn read_svg(bytes: &[u8]) -> Result<Self, NotPicture> {
        if !bytes.windows(4).any(|part| part == b"<svg") {
            return Err(NotPicture::OtherKind);
        }
        if bytes.len() > MOST_BYTES {
            return Err(NotPicture::TooLarge);
        }
        let shapes = Shapes::read(bytes).ok_or(NotPicture::BrokenSvg)?;
        let side = |side: f64| side.round().max(1.) as u32;
        let (width, height) = (side(shapes.width), side(shapes.height));
        Ok(Self::new(bytes, "image/svg+xml", width, height))
    }

    fn new(bytes: &[u8], mime_type: &'static str, width: u32, height: u32) -> Self {
        let content = Base64::encode_string(bytes);
        Self {
            address: format!("data:{mime_type};base64,{content}"),
            mime_type,
            width,
            height,
        }
    }
}

/// The pixels of a picture that the drawing carries.
pub(crate) fn size_of(address: &str) -> Option<(f64, f64)> {
    let (_, content) = address.split_once(";base64,")?;
    let content = Base64::decode_vec(content).ok()?;
    let reader = ImageReader::new(Cursor::new(&content[..])).with_guessed_format();
    let (width, height) = reader.ok()?.into_dimensions().ok()?;
    Some((f64::from(width), f64::from(height)))
}

/// A new file with only the pixels of a part, and where they are: left, top, right and bottom in
/// parts of the old file. That can be a little more than was asked, because no pixel is cut in two.
/// `None` also when it is not sure which part was meant.
pub(crate) fn part_of(address: &str, crop: Crop) -> Option<(String, [f64; 4])> {
    let (_, content) = address.split_once(";base64,")?;
    let content = Base64::decode_vec(content).ok()?;
    let reader = ImageReader::new(Cursor::new(&content[..])).with_guessed_format();
    let reader = reader.ok()?;
    let format = reader.format()?;
    let mut decoder = reader.into_decoder().ok()?;
    // The app shows a photo as its pixels are, but Excalidraw and browsers turn it the way in which
    // the camera was held. Only a file whose size changes with that tells who cropped it.
    let (wide, high) = decoder.dimensions();
    let is_size = |wide: u32, high: u32| {
        (f64::from(wide) - crop.natural_width).abs() < 0.5
            && (f64::from(high) - crop.natural_height).abs() < 0.5
    };
    let may_be_turned = match decoder.orientation().ok()? {
        Orientation::NoTransforms => false,
        Orientation::Rotate180 | Orientation::FlipHorizontal | Orientation::FlipVertical => true,
        _ => is_size(high, wide),
    };
    if !is_size(wide, high) || may_be_turned {
        return None;
    }
    let profile = decoder.icc_profile().ok().flatten();
    let image = DynamicImage::from_decoder(decoder).ok()?;
    let side = |start: f64, length: f64, pixels: u32| {
        let end = (start + length - NOTHING).ceil().max(0.) as u32;
        let start = (start + NOTHING).floor().max(0.) as u32;
        let start = start.min(pixels.saturating_sub(1));
        (start, end.clamp(start + 1, pixels.max(1)))
    };
    let ((left, right), (top, bottom)) = (
        side(crop.x, crop.width, wide),
        side(crop.y, crop.height, high),
    );
    let image = image.crop_imm(left, top, right - left, bottom - top);

    // The colors of another space, such as those of printers, are gone after decoding.
    let profile = profile.filter(|it| it.get(16..20) == Some(b"RGB ") && image.color().has_color());
    let mut bytes = Vec::new();
    let mime_type = match format {
        ImageFormat::Jpeg => {
            let encoder = JpegEncoder::new_with_quality(&mut bytes, PART_QUALITY);
            write(&image, encoder, profile)?;
            "image/jpeg"
        }
        _ => {
            write(&image, PngEncoder::new(&mut bytes), profile)?;
            "image/png"
        }
    };
    let content = Base64::encode_string(&bytes);
    let (wide, high) = (f64::from(wide), f64::from(high));
    let held = [
        f64::from(left) / wide,
        f64::from(top) / high,
        f64::from(right) / wide,
        f64::from(bottom) / high,
    ];
    Some((format!("data:{mime_type};base64,{content}"), held))
}

fn write(
    image: &DynamicImage,
    mut encoder: impl ImageEncoder,
    profile: Option<Vec<u8>>,
) -> Option<()> {
    if let Some(profile) = profile {
        encoder.set_icc_profile(profile).ok()?;
    }
    image.write_with_encoder(encoder).ok()
}

/// The text of an SVG that the drawing itself carries.
pub(crate) fn svg_in(address: &str) -> Option<Vec<u8>> {
    let (kind, content) = address.split_once(";base64,")?;
    let kind = kind.split(';').next()?;
    (kind == SVG_KIND).then(|| Base64::decode_vec(content).ok())?
}

/// Only pixels that the drawing itself carries. An address could lead to any file of the user.
pub(crate) fn is_picture(address: &str) -> bool {
    let address = address.strip_prefix("data:image/");
    let Some((kind, content)) = address.and_then(|rest| rest.split_once(";base64,")) else {
        return false;
    };
    let format = match kind {
        "png" => ImageFormat::Png,
        "jpeg" | "jpg" => ImageFormat::Jpeg,
        "gif" => ImageFormat::Gif,
        "webp" => ImageFormat::WebP,
        _ => return false,
    };
    let Ok(content) = Base64::decode_vec(content) else {
        return false;
    };
    ImageReader::with_format(Cursor::new(&content[..]), format)
        .into_dimensions()
        .is_ok_and(|(width, height)| u64::from(width) * u64::from(height) <= MOST_PIXELS)
}
