use std::{io::Cursor, ops::Range};

use anyhow::{Result, ensure};
use base64ct::{Base64, Encoding};
use image::ImageFormat;
use language::{Text, tr};
use markdown::{
    Block, Document, Inline, InlineKind, LinkTarget, PropertyChange, Section, Value, WikiLinkKind,
    patch_frontmatter,
};
use picture_limits::{PictureLimits, measure};
use serde::Deserialize;
use settings::EditorSettings;
use vault::{Vault, VaultPath};
use workspace::{attachment_folder, link_destination};

const UNTITLED: Text = tr!("Shared note");
/// Of a title or a name, which are one line.
const LONGEST_LINE: usize = 120;
/// The room in memory for the pictures of one page together.
const MOST_PIXELS: u64 = 200_000_000;
/// Characters that a file name cannot have on some system, or that end a link to it.
const NOT_IN_NAMES: &[char] = &[
    '<', '>', ':', '"', '/', '\\', '|', '?', '*', '[', ']', '#', '^',
];

/// The page of a public link. A stranger may have written all of it.
#[derive(Debug)]
pub(crate) struct SharedNote {
    pub title: String,
    pub author: Option<String>,
    pub markdown: String,
    tags: Vec<String>,
    pub pictures: Vec<SharedPicture>,
    /// Pictures that came with the page and are not in `pictures`.
    pub left_out: usize,
}

#[derive(Debug)]
pub(crate) struct SharedPicture {
    /// As the Markdown names it.
    destination: String,
    pub extension: &'static str,
    pub bytes: Vec<u8>,
}

#[derive(Deserialize)]
struct Page {
    v: u8,
    #[serde(default)]
    title: String,
    markdown: String,
    #[serde(default)]
    attachments: Vec<Attachment>,
    author: Option<String>,
    #[serde(default)]
    tags: Vec<String>,
}

#[derive(Deserialize)]
struct Attachment {
    path: String,
    data: String,
}

fn line(text: &str) -> String {
    let words = text.split(|letter: char| letter.is_whitespace() || letter.is_control());
    let words: Vec<_> = words.filter(|word| !word.is_empty()).collect();
    words.join(" ").chars().take(LONGEST_LINE).collect()
}

impl SharedNote {
    pub fn parse(page: &[u8]) -> Result<Self> {
        let page: Page = serde_json::from_slice(page)?;
        ensure!(page.v == 1, "version {} of a page is not known", page.v);
        let mut left = MOST_PIXELS;
        let count = page.attachments.len();
        let pictures = page.attachments.into_iter().filter_map(|attachment| {
            let bytes = Base64::decode_vec(&attachment.data).ok()?;
            let PictureLimits { still, animated } = PictureLimits::FROM_THE_WEB;
            let limits = PictureLimits {
                still: still.min(left),
                animated: animated.min(left),
            };
            let (format, pixels) = measure(Cursor::new(&bytes), limits).ok()?;
            let extension = extension(format)?;
            left -= pixels;
            Some(SharedPicture {
                destination: attachment.path,
                extension,
                bytes,
            })
        });
        let pictures: Vec<_> = pictures.collect();
        let title = Some(line(&page.title)).filter(|title| !title.is_empty());
        Ok(Self {
            title: title.unwrap_or_else(|| UNTITLED.to_string()),
            author: page.author.map(|author| line(&author)),
            markdown: page.markdown,
            tags: page.tags.iter().map(|tag| line(tag)).collect(),
            left_out: count - pictures.len(),
            pictures,
        })
    }

    pub fn picture_at(&self, destination: &str) -> Option<usize> {
        let mut pictures = self.pictures.iter();
        pictures.position(|picture| picture.destination == destination)
    }

    /// Writes the note with its pictures as new files, and gives its path.
    pub fn save(&self, vault: &Vault, settings: &EditorSettings) -> Result<VaultPath> {
        let name = file_name(&self.title);
        let note = VaultPath::parse(&format!("{name}.md"))
            .or_else(|_| VaultPath::parse(&format!("{UNTITLED}.md")))?;
        let note = vault.snapshot().available_path(&note);
        let (name, _) = note.split_extension();
        let folder = attachment_folder(settings, &note)?;
        let places = places(&self.markdown)?;
        let mut files = vec![None; self.pictures.len()];
        let mut text = self.markdown.clone();
        for Place { range, is_wiki } in places.into_iter().rev() {
            let destination = markdown::unescape(&self.markdown[range.clone()]);
            let Some(index) = self.picture_at(&destination) else {
                continue;
            };
            let file: &VaultPath = match &mut files[index] {
                Some(file) => file,
                none => {
                    let picture = &self.pictures[index];
                    let file = format!("{name} {}.{}", index + 1, picture.extension);
                    let path = vault.snapshot().available_path(&folder.resolve(&file)?);
                    none.insert(vault.create(&path, &picture.bytes)?.path)
                }
            };
            let destination = match is_wiki {
                true => file.as_str().to_owned(),
                false => link_destination(file, &note),
            };
            text.replace_range(range, &destination);
        }
        Ok(vault.create(&note, self.with_tags(text)?)?.path)
    }

    /// The text names some of the tags. The others were properties, which stay out of the page.
    fn with_tags(&self, text: String) -> Result<String> {
        let named = Document::parse(&text)?.tag_names(&text);
        let tags = self.tags.iter().filter(|tag| !named.contains(tag));
        let tags: Vec<_> = tags.cloned().map(Value::String).collect();
        if tags.is_empty() {
            return Ok(text);
        }
        let change = PropertyChange::Set {
            key: "tags".to_owned(),
            value: Value::List(tags),
        };
        Ok(patch_frontmatter(&text, &[change])?.apply(&text))
    }
}

/// Of the kinds that a page can show. No SVG, because one can name files of this computer and
/// addresses.
fn extension(format: ImageFormat) -> Option<&'static str> {
    match format {
        ImageFormat::Bmp => Some("bmp"),
        ImageFormat::Gif => Some("gif"),
        ImageFormat::Jpeg => Some("jpg"),
        ImageFormat::Png => Some("png"),
        ImageFormat::WebP => Some("webp"),
        _ => None,
    }
}

fn file_name(title: &str) -> String {
    let name = line(&title.replace(NOT_IN_NAMES, " "));
    name.trim_matches(['.', ' ']).to_owned()
}

/// Where the text names a picture.
struct Place {
    range: Range<usize>,
    is_wiki: bool,
}

/// In the order of the text.
fn places(text: &str) -> Result<Vec<Place>, markdown::Error> {
    let document = Document::parse(text)?;
    let mut places = Vec::new();
    for section in document.sections() {
        for block in section.blocks() {
            in_block(section, block, &mut places);
        }
    }
    places.sort_by_key(|place| place.range.start);
    Ok(places)
}

fn in_block(section: Section<'_>, block: &Block, places: &mut Vec<Place>) {
    for inline in block.inlines() {
        in_inline(section, inline, places);
    }
    for (section, child) in section.children(block) {
        in_block(section, child, places);
    }
}

fn in_inline(section: Section<'_>, inline: &Inline, places: &mut Vec<Place>) {
    let found = match &inline.kind {
        InlineKind::Image(link) => match link.target {
            LinkTarget::Inline { destination, .. } => Some((destination, false)),
            LinkTarget::Reference { .. } => None,
        },
        InlineKind::WikiLink(link) if link.kind == WikiLinkKind::Embed => Some((link.target, true)),
        _ => None,
    };
    places.extend(found.map(|(span, is_wiki)| Place {
        range: section.resolve(span),
        is_wiki,
    }));
    for child in inline.kind.children() {
        in_inline(section, child, places);
    }
}
