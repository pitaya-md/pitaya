//! Checks the pictures that themes put behind the app, which come from strangers. Nothing here
//! decodes one.

use language::tr;
use std::{io::Cursor, sync::Arc};

use image::{ImageFormat, ImageReader, codecs::webp::WebPDecoder};
use usvg::{
    ClipPath, Group, ImageHrefResolver, Mask, Node, Options, Tree, WriteOptions,
    roxmltree::{Document, ParsingOptions},
};

language::translations!();

/// For one picture.
pub const MOST_BYTES: usize = 32 * 1024 * 1024;
/// For one theme.
pub const MOST_FILES: usize = 8;
/// For all pictures of one theme.
pub const MOST_BYTES_OF_THEME: usize = 64 * 1024 * 1024;

const MOST_PIXELS: u64 = 16_000_000;
/// What every graphics chip can hold.
const MOST_SIDE: u32 = 8_192;
const MOST_BYTES_OF_DRAWING: usize = 1024 * 1024;
/// A shape can be used many times, so the drawing that is written can be larger than its file.
const MOST_WRITTEN: usize = 4 * MOST_BYTES_OF_DRAWING;
const MOST_NODES: u32 = 10_000;
/// Each layer inside of another one takes the memory of a whole picture.
const MOST_LAYERS: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, thiserror::Error)]
pub enum PictureError {
    #[error("{}", tr!("the file is damaged or not a PNG, JPEG, WebP or SVG"))]
    Broken,
    #[error("{}", tr!("the picture is too large"))]
    TooLarge,
    #[error("{}", tr!("the picture moves"))]
    Animated,
    #[error("{}", tr!("the drawing has text, pictures, patterns or effects"))]
    NotOnlyShapes,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PictureKind {
    Png,
    Jpeg,
    WebP,
    /// An SVG of this size, with nothing but shapes and their colors.
    Drawing {
        width: f32,
        height: f32,
    },
}

/// A picture that takes no more memory than it may.
#[derive(Clone, Debug, PartialEq)]
pub struct PictureFile {
    kind: PictureKind,
    bytes: Arc<[u8]>,
}

impl PictureFile {
    pub fn read(bytes: Vec<u8>) -> Result<Self, PictureError> {
        if bytes.len() > MOST_BYTES {
            return Err(PictureError::TooLarge);
        }
        let kind = match image::guess_format(&bytes) {
            Ok(ImageFormat::Png) => PictureKind::Png,
            Ok(ImageFormat::Jpeg) => PictureKind::Jpeg,
            Ok(ImageFormat::WebP) => PictureKind::WebP,
            Ok(ImageFormat::Gif) => return Err(PictureError::Animated),
            Ok(_) => return Err(PictureError::Broken),
            Err(_) => return Self::drawing(&bytes),
        };
        let reader = ImageReader::new(Cursor::new(&bytes[..])).with_guessed_format();
        let size = reader.map(ImageReader::into_dimensions);
        let Ok(Ok((width, height))) = size else {
            return Err(PictureError::Broken);
        };
        let is_long = width.max(height) > MOST_SIDE;
        if is_long || u64::from(width) * u64::from(height) > MOST_PIXELS {
            return Err(PictureError::TooLarge);
        }
        if kind == PictureKind::WebP {
            let decoder = WebPDecoder::new(Cursor::new(&bytes[..]));
            if decoder.map_err(|_| PictureError::Broken)?.has_animation() {
                return Err(PictureError::Animated);
            }
        }
        Ok(Self {
            kind,
            bytes: bytes.into(),
        })
    }

    pub fn kind(&self) -> PictureKind {
        self.kind
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    fn drawing(bytes: &[u8]) -> Result<Self, PictureError> {
        if bytes.len() > MOST_BYTES_OF_DRAWING {
            return Err(PictureError::TooLarge);
        }
        let source = str::from_utf8(bytes).map_err(|_| PictureError::Broken)?;
        let options = ParsingOptions {
            allow_dtd: true,
            nodes_limit: MOST_NODES,
            ..ParsingOptions::default()
        };
        let document = Document::parse_with_options(source, options);
        let document = document.map_err(|_| PictureError::Broken)?;
        let mut names = document.descendants().map(|node| node.tag_name().name());
        if names.any(|name| ["text", "image", "filter", "pattern"].contains(&name)) {
            return Err(PictureError::NotOnlyShapes);
        }
        let options = Options {
            // Without it an address could be a file of this computer.
            image_href_resolver: ImageHrefResolver {
                resolve_data: Box::new(|_, _, _| None),
                resolve_string: Box::new(|_, _| None),
            },
            ..Options::default()
        };
        let tree = Tree::from_xmltree(&document, &options).map_err(|_| PictureError::Broken)?;
        if !fits(tree.root(), MOST_LAYERS) {
            return Err(PictureError::TooLarge);
        }
        let written = tree.to_string(&WriteOptions::default());
        if written.len() > MOST_WRITTEN {
            return Err(PictureError::TooLarge);
        }
        Ok(Self {
            kind: PictureKind::Drawing {
                width: tree.size().width(),
                height: tree.size().height(),
            },
            bytes: written.into_bytes().into(),
        })
    }
}

/// Whether nothing in the group needs more than `layers` inside of each other.
fn fits(group: &Group, layers: usize) -> bool {
    let left = match group.should_isolate() {
        true => layers.checked_sub(1),
        false => Some(layers),
    };
    let Some(left) = left else {
        return false;
    };
    group.clip_path().is_none_or(|clip| clip_fits(clip, left))
        && group.mask().is_none_or(|mask| mask_fits(mask, left))
        && group.children().iter().all(|node| match node {
            Node::Group(group) => fits(group, left),
            _ => true,
        })
}

fn clip_fits(clip: &ClipPath, layers: usize) -> bool {
    let Some(left) = layers.checked_sub(1) else {
        return false;
    };
    fits(clip.root(), left) && clip.clip_path().is_none_or(|clip| clip_fits(clip, left))
}

fn mask_fits(mask: &Mask, layers: usize) -> bool {
    let Some(left) = layers.checked_sub(1) else {
        return false;
    };
    fits(mask.root(), left) && mask.mask().is_none_or(|mask| mask_fits(mask, left))
}

#[cfg(test)]
mod tests {
    use image::{Frame, RgbaImage, codecs::gif::GifEncoder};

    use super::*;

    fn drawing(inside: &str) -> Vec<u8> {
        let namespace = "xmlns='http://www.w3.org/2000/svg'";
        format!("<svg {namespace} width='90' height='60'>{inside}</svg>").into_bytes()
    }

    #[test]
    fn pictures_from_strangers_are_held_to_the_limits() {
        let mut png = Vec::new();
        let picture = RgbaImage::new(30, 20);
        picture
            .write_to(&mut Cursor::new(&mut png), ImageFormat::Png)
            .unwrap();
        let read = PictureFile::read(png.clone()).unwrap();
        assert_eq!((read.kind(), read.bytes()), (PictureKind::Png, &png[..]));

        // The width and the height are in the header, which a checksum follows.
        const HUGE: &[u8] = include_bytes!("../../picture_limits/src/huge.png");
        assert_eq!(
            PictureFile::read(HUGE.to_vec()),
            Err(PictureError::TooLarge)
        );
        let mut animation = Vec::new();
        GifEncoder::new(&mut animation)
            .encode_frames(vec![Frame::new(RgbaImage::new(9, 9)); 2])
            .unwrap();
        assert_eq!(PictureFile::read(animation), Err(PictureError::Animated));
        assert_eq!(PictureFile::read(Vec::new()), Err(PictureError::Broken));
    }

    #[test]
    fn a_drawing_keeps_only_its_shapes() {
        let shapes = "<script>alert(1)</script><rect width='90' height='60' fill='#abc'/>";
        let read = PictureFile::read(drawing(shapes)).unwrap();
        let kind = PictureKind::Drawing {
            width: 90.,
            height: 60.,
        };
        assert_eq!(read.kind(), kind);
        let written = str::from_utf8(read.bytes()).unwrap();
        assert!(written.contains("#aabbcc") && !written.contains("alert"));

        let file = env!("CARGO_MANIFEST_DIR");
        let picture = format!("<image width='9' height='9' href='{file}/Cargo.toml'/>");
        let refused = PictureFile::read(drawing(&picture));
        assert_eq!(refused, Err(PictureError::NotOnlyShapes));

        let shape = "<rect width='90' height='60'/><circle r='30'/>";
        let deep = "<g opacity='.9'>".repeat(40) + shape + &"</g>".repeat(40);
        let refused = PictureFile::read(drawing(&deep));
        assert_eq!(refused, Err(PictureError::TooLarge));
    }
}
