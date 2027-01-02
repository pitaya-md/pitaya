//! A file of a few bytes can hold a picture that takes many gigabytes when it is drawn, and GPUI
//! draws any size. This looks at the header first, and at how many frames an animation has.

mod svg;

use language::tr;
use std::{
    collections::HashSet,
    fs,
    io::{Cursor, Error as IoError, ErrorKind},
    path::Path,
    sync::Arc,
};

use gpui::{App, Asset, Global, ImageAssetLoader, ImageCacheError, RenderImage, Resource};
use image::{
    AnimationDecoder, Frames, ImageError, ImageFormat, ImageReader,
    codecs::{gif::GifDecoder, webp::WebPDecoder},
};

language::translations!();

/// How many pixels a picture may have. Each one takes four bytes in the app, and as many again in the
/// graphics chip.
#[derive(Clone, Copy, Debug)]
pub struct PictureLimits {
    pub still: u64,
    /// Of all frames together, because they are in memory at once.
    pub animated: u64,
}

/// GPUI reads no larger file.
const MOST_FILE_BYTES: u64 = 128 * 1024 * 1024;

impl PictureLimits {
    /// For what the user chose to keep. The largest photos of a camera or a phone fit.
    pub const OWN: Self = Self {
        still: 120_000_000,
        animated: 250_000_000,
    };
    /// For what someone else put on the web.
    pub const FROM_THE_WEB: Self = Self {
        still: 50_000_000,
        animated: 100_000_000,
    };
}

#[derive(Debug, thiserror::Error)]
pub enum Refused {
    #[error("{}", tr!("the picture is too large"))]
    TooLarge,
    #[error(transparent)]
    Read(#[from] IoError),
    #[error(transparent)]
    Decode(#[from] ImageError),
    #[error("{}", tr!("the drawing cannot be read: {error}", error = .0))]
    Svg(#[from] usvg::Error),
    #[error("{}", tr!("the drawing names a file of this computer"))]
    NamesFile,
}

/// The kind of a picture and the pixels that it takes in memory. It takes bytes and not any reader,
/// because each kind of reader adds its own copy of every picture format to the app.
pub fn measure(file: &[u8], limits: PictureLimits) -> Result<(ImageFormat, u64), Refused> {
    let file = Cursor::new(file);
    let reader = ImageReader::new(file.clone()).with_guessed_format()?;
    let format = reader.format();
    let (width, height) = reader.into_dimensions()?;
    let pixels = u64::from(width) * u64::from(height);
    if pixels > limits.still {
        return Err(Refused::TooLarge);
    }
    let pixels = match format {
        Some(ImageFormat::Gif) => of_frames(GifDecoder::new(file)?.into_frames(), pixels, limits)?,
        Some(ImageFormat::WebP) => {
            let decoder = WebPDecoder::new(file)?;
            match decoder.has_animation() {
                true => of_frames(decoder.into_frames(), pixels, limits)?,
                false => pixels,
            }
        }
        _ => pixels,
    };
    let format = format
        .ok_or_else(|| ImageError::Unsupported(image::error::ImageFormatHint::Unknown.into()))?;
    Ok((format, pixels))
}

fn of_frames(frames: Frames<'_>, pixels: u64, limits: PictureLimits) -> Result<u64, Refused> {
    let mut all = 0;
    for _ in frames {
        all += pixels.max(1);
        if all > limits.animated {
            return Err(Refused::TooLarge);
        }
    }
    Ok(all)
}

pub use svg::{SMOOTHING, SvgLoader, check_svg, drawing_scale};

#[derive(Clone, Debug)]
pub enum Unshown {
    TooLarge,
    Other(ImageCacheError),
}

impl From<Refused> for Unshown {
    fn from(refused: Refused) -> Self {
        match refused {
            Refused::TooLarge => Self::TooLarge,
            other => Self::Other(IoError::other(other).into()),
        }
    }
}

/// The files that [`PictureLoader`] read, because GPUI keeps them until it is told not to.
#[derive(Default)]
struct Loaded(HashSet<Arc<Path>>);

impl Global for Loaded {}

/// Reads the pictures of a vault within [`PictureLimits::OWN`]. The app has no web client for the
/// others, so only files are measured.
#[derive(Clone)]
pub enum PictureLoader {}

impl PictureLoader {
    /// Lets go of a picture whose file changed. Whether there was one, so that the windows have to
    /// be drawn again.
    pub fn forget(file: &Path, cx: &mut App) -> bool {
        let Some(file) = cx.default_global::<Loaded>().0.take(file) else {
            return false;
        };
        let source = Resource::Path(file);
        if let Some(Ok(image)) = cx.fetch_asset::<Self>(&source) {
            cx.drop_image(image, None);
        }
        cx.remove_asset::<Self>(&source);
        true
    }
}

impl Asset for PictureLoader {
    type Source = Resource;
    type Output = Result<Arc<RenderImage>, Unshown>;

    fn load(
        source: Self::Source,
        cx: &mut App,
    ) -> impl Future<Output = Self::Output> + Send + 'static {
        if let Resource::Path(file) = &source {
            cx.default_global::<Loaded>().0.insert(file.clone());
        }
        let renderer = cx.svg_renderer();
        let picture = ImageAssetLoader::load(source.clone(), cx);
        async move {
            if let Resource::Path(file) = &source
                && let Some(drawing) = check_file(file)?
            {
                return svg::draw_svg(&drawing, &renderer);
            }
            picture.await.map_err(Unshown::Other)
        }
    }
}

/// Gives the text of a drawing, which is still to be checked.
fn check_file(path: &Path) -> Result<Option<Vec<u8>>, Refused> {
    let file = path.metadata()?;
    // To open a named pipe can wait forever.
    if !file.is_file() {
        return Err(IoError::from(ErrorKind::InvalidInput).into());
    }
    if file.len() > MOST_FILE_BYTES {
        return Err(Refused::TooLarge);
    }
    let bytes = fs::read(path)?;
    match image::guess_format(&bytes) {
        Ok(_) => measure(&bytes, PictureLimits::OWN).map(|_| None),
        Err(_) => Ok(Some(bytes)),
    }
}

#[cfg(test)]
mod tests {
    use base64ct::{Base64, Encoding};
    use image::{Frame, RgbaImage, codecs::gif::GifEncoder};

    use super::*;

    /// 66 bytes of a PNG that says it has 30,000 × 30,000 pixels.
    const HUGE: &[u8] = include_bytes!("huge.png");

    #[test]
    fn a_small_file_cannot_ask_for_a_huge_picture() {
        let any = PictureLimits {
            still: u64::MAX,
            animated: u64::MAX,
        };
        let (_, pixels) = measure(HUGE, any).unwrap();
        assert_eq!(pixels, 900_000_000);
        let refused = measure(HUGE, PictureLimits::OWN);
        assert!(matches!(refused, Err(Refused::TooLarge)));

        let huge = Base64::encode_string(HUGE);
        let drawing = |image: &str| {
            let image = format!("<image width='9' height='9' href='{image}'/>");
            format!("<svg xmlns='http://www.w3.org/2000/svg' width='9' height='9'>{image}</svg>")
        };
        let inside = drawing(&format!("data:image/png;base64,{huge}"));
        let deeper = Base64::encode_string(inside.as_bytes());
        let deeper = drawing(&format!("data:image/svg+xml;base64,{deeper}"));
        for drawing in [inside, deeper] {
            let checked = check_svg(drawing.as_bytes());
            assert!(matches!(checked, Err(Refused::TooLarge)), "{checked:?}");
        }
        let checked = check_svg(drawing(env!("CARGO_MANIFEST_DIR")).as_bytes());
        assert!(matches!(checked, Err(Refused::NamesFile)), "{checked:?}");
        let scale = check_svg(drawing("https://example.org/a.png").as_bytes()).unwrap();
        assert_eq!(scale, 1.);
        let huge = "<svg xmlns='http://www.w3.org/2000/svg' width='60000' height='60000'/>";
        let side = 2. * 60_000. * check_svg(huge.as_bytes()).unwrap();
        assert!(side * side < 16_100_000., "{side}");

        let mut animation = Vec::new();
        let frames = vec![Frame::new(RgbaImage::new(10, 10)); 3];
        GifEncoder::new(&mut animation)
            .encode_frames(frames)
            .unwrap();
        let measured = |animated: u64| {
            let limits = PictureLimits {
                still: 100,
                animated,
            };
            measure(&animation, limits)
        };
        assert!(matches!(measured(299), Err(Refused::TooLarge)));
        assert!(matches!(measured(300), Ok((ImageFormat::Gif, 300))));
    }
}
