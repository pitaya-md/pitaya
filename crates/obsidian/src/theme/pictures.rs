//! The pictures that a theme puts behind the window, as files.

use language::tr;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    iter,
    sync::Arc,
};

use css::{
    BackgroundSize, Color, ComputedStyle, Length, Longhand, Match, PseudoElement, Resolver, Value,
};
use parking_lot::Mutex;
use picture_files::{MOST_BYTES_OF_THEME, MOST_FILES, PictureError, PictureFile, PictureKind};
use xxhash_rust::xxh3::xxh3_64;

use super::{
    convert::Page,
    data_url,
    icons::{BACKGROUNDS, can_set_icon, is_drawn, is_online, url},
    page::{Element, Part},
    rules::Rule,
};

const FOLDER: &str = "images";
/// Why a picture of a theme did not come along.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, thiserror::Error)]
pub enum PictureReason {
    #[error("{}", tr!("the theme takes it from the internet"))]
    Online,
    #[error("{}", tr!("it does not fill its place, but repeats or has a size of its own"))]
    Repeated,
    #[error("{}", tr!("the theme has too many"))]
    TooMany,
    #[error(transparent)]
    Refused(#[from] PictureError),
}

/// The pictures that a theme shows on any page, read once.
#[derive(Default)]
pub(super) struct PictureFiles {
    found: Mutex<HashMap<Arc<str>, Found>>,
    /// Those that do not fill an element somewhere. They may fill another one.
    repeated: Mutex<BTreeSet<Arc<str>>>,
}

type Found = Result<Arc<File>, PictureReason>;

struct File {
    /// In the folder of the theme.
    path: String,
    bytes: Vec<u8>,
}

#[derive(Default)]
pub(super) struct Pictures {
    /// Their paths in the folder of the theme.
    pub files: Vec<(String, Vec<u8>)>,
    pub left_out: Vec<PictureReason>,
}

/// The parts of the page behind each other that are one place in Pitaya, from the inside out.
const WINDOW: &[Part] = &[Part::WORKSPACE, Part::MAIN, Part::APP, Part::BODY];
const SIDEBAR: &[Part] = &[
    Part::FILE_LIST,
    Part::FILES,
    Part::LEFT_LEAF,
    Part::LEFT_TABS,
    Part::LEFT_SPLIT,
];
const NOTE: &[Part] = &[Part::PREVIEW, Part::READING, Part::VIEW, Part::NOTE];
const MAIN: &[Part] = &[Part::LEAF, Part::TAB_CONTENT, Part::TABS, Part::ROOT_SPLIT];
pub(super) const PLACES: [(&str, &[Part]); 4] = [
    (".app-shell", WINDOW),
    (".app-sidebar", SIDEBAR),
    (".app-main", MAIN),
    (".markdown-surface", NOTE),
];
const INSERTED: [PseudoElement; 2] = [PseudoElement::After, PseudoElement::Before];

/// The parts that may have a picture before or after them, which the rules of a theme tell.
pub(super) struct PictureSearch(Vec<(Part, PseudoElement)>);

impl PictureSearch {
    pub(super) fn new(resolver: &Resolver<'_>) -> Self {
        let mut found = Vec::new();
        for rule in resolver.active_selectors() {
            let mut declarations = rule.declarations().iter();
            if !declarations.any(|declaration| BACKGROUNDS.contains(&declaration.name())) {
                continue;
            }
            let selector = rule.selector();
            for inserted in INSERTED {
                if !selector.contains(inserted.name()) {
                    continue;
                }
                let parts = PLACES.iter().flat_map(|(_, parts)| *parts);
                let named = parts.filter(|part| part.is_named_in(selector));
                found.extend(named.map(|part| (*part, inserted)));
            }
        }
        Self(found)
    }

    fn inserted(&self, part: Part) -> impl Iterator<Item = PseudoElement> {
        INSERTED
            .into_iter()
            .filter(move |inserted| self.0.contains(&(part, *inserted)))
    }

    /// The picture of each of the [`PLACES`], if it can be seen.
    pub(super) fn on_page(
        &self,
        files: &PictureFiles,
        resolver: &mut Resolver<'_>,
        page: Element<'_>,
        styles: &[ComputedStyle],
    ) -> [Option<PagePicture>; PLACES.len()] {
        PLACES.map(|(_, parts)| {
            for &part in parts {
                let own = &styles[part.index()];
                let element = Element { part, ..page };
                for inserted in self.inserted(part) {
                    let matches = resolver.matches_of(&element, Some(inserted));
                    if !matches.iter().any(can_set_icon) {
                        continue;
                    }
                    let style = resolver.cascade(&matches, Some(own));
                    let picture = is_drawn(&style).then(|| files.picture_of(&style)).flatten();
                    if picture.is_some() {
                        return picture;
                    }
                }
                if let Some(picture) = files.picture_of(own) {
                    return Some(picture);
                }
                let color = own.get(Longhand::BackgroundColor);
                if matches!(color, Some(Value::Color(color)) if color.alpha >= 1.) {
                    return None;
                }
            }
            None
        })
    }

    /// The rules behind the pictures that are inserted into a page.
    pub(super) fn rules_of(&self, resolver: &mut Resolver<'_>, page: Element<'_>) -> Vec<u64> {
        let mut rules = Vec::new();
        for &part in PLACES.iter().flat_map(|(_, parts)| *parts) {
            for inserted in self.inserted(part) {
                let matches = resolver.matches_of(&Element { part, ..page }, Some(inserted));
                rules.extend(matches.iter().map(Match::rule_key));
                rules.push(u64::MAX);
            }
        }
        rules
    }
}

#[derive(Clone)]
pub(super) struct PagePicture {
    file: Arc<File>,
    size: &'static str,
}

impl PictureFiles {
    /// The picture of an element, if it can come along.
    fn picture_of(&self, style: &ComputedStyle) -> Option<PagePicture> {
        let address = url(style, Longhand::BackgroundImage)?.as_str();
        if address.is_empty() {
            return None;
        }
        let Some(size) = size_of(style) else {
            self.repeated.lock().insert(address.into());
            return None;
        };
        let mut all = self.found.lock();
        if !all.contains_key(address) {
            all.insert(address.into(), read(address).map(Arc::new));
        }
        let file = all.get(address)?.as_ref().ok()?;
        Some(PagePicture {
            file: Arc::clone(file),
            size,
        })
    }

    /// The files that the converted stylesheets name.
    pub(super) fn take(&self, stylesheets: &[String; 2]) -> Pictures {
        let mut pictures = Pictures::default();
        let mut named = BTreeMap::new();
        for found in self.found.lock().values() {
            match found {
                Ok(file) => {
                    let mut sheets = stylesheets.iter().enumerate();
                    let place =
                        sheets.find_map(|(index, sheet)| Some((index, sheet.find(&file.path)?)));
                    if let Some(place) = place {
                        named.insert(place, Arc::clone(file));
                    }
                }
                Err(reason) => pictures.left_out.push(*reason),
            }
        }
        let repeated = self.repeated.lock().len();
        let repeated = iter::repeat_n(PictureReason::Repeated, repeated);
        pictures.left_out.extend(repeated);
        let mut size = 0;
        for file in named.into_values() {
            size += file.bytes.len();
            if pictures.files.len() < MOST_FILES && size <= MOST_BYTES_OF_THEME {
                pictures.files.push((file.path.clone(), file.bytes.clone()));
            } else {
                pictures.left_out.push(PictureReason::TooMany);
            }
        }
        pictures.left_out.sort();
        pictures
    }
}

/// `None` when the picture does not fill the element.
fn size_of(style: &ComputedStyle) -> Option<&'static str> {
    let full = Some(Length::percent(100.));
    match style.get(Longhand::BackgroundSize) {
        Some(Value::BackgroundSize(size)) => match *size {
            BackgroundSize::Cover => Some("cover"),
            BackgroundSize::Contain => Some("contain"),
            BackgroundSize::Sides { width, height } => {
                (width == full && height == full).then_some("100% 100%")
            }
        },
        _ => None,
    }
}

fn read(address: &str) -> Result<File, PictureReason> {
    if is_online(address) {
        return Err(PictureReason::Online);
    }
    let bytes = data_url::read(address).ok_or(PictureError::Broken)?;
    let picture = PictureFile::read(bytes.trim_ascii_start().to_vec())?;
    let extension = match picture.kind() {
        PictureKind::Png => "png",
        PictureKind::Jpeg => "jpg",
        PictureKind::WebP => "webp",
        PictureKind::Drawing { .. } => "svg",
    };
    let bytes = picture.bytes().to_vec();
    Ok(File {
        path: format!("{FOLDER}/{:016x}.{extension}", xxh3_64(&bytes)),
        bytes,
    })
}

impl Page {
    /// Puts the pictures in their places, and what is over the one of the window in Obsidian also
    /// over it here.
    pub(super) fn picture_rules(&self) -> Vec<Rule> {
        let [window, sidebar, main, note] = self.pictures();
        let sidebar_cover = self.cover(SIDEBAR);
        let main_cover = self.cover(&[NOTE, MAIN].concat());
        let shows = |cover: Color, own: &Option<PagePicture>| own.is_none() && cover.alpha < 1.;
        let window = window
            .as_ref()
            .filter(|_| shows(sidebar_cover, sidebar) || shows(main_cover, main) && note.is_none());
        let covers = window.map(|_| [None, Some(sidebar_cover), Some(main_cover), None]);
        let covers = covers.unwrap_or_default();
        let pictures = [window, sidebar.as_ref(), main.as_ref(), note.as_ref()];
        let places = PLACES.iter().zip(pictures).zip(covers);
        let rules = places.filter_map(|(((selector, _), picture), cover)| {
            let mut declarations = Vec::new();
            if let Some(cover) = cover.filter(|cover| cover.alpha > 0.) {
                declarations.push((Longhand::BackgroundColor.name().into(), cover.to_string()));
            }
            if let Some(PagePicture { file, size }) = picture {
                declarations.extend([
                    (
                        Longhand::BackgroundImage.name().into(),
                        format!("url(\"{}\")", file.path),
                    ),
                    (Longhand::BackgroundSize.name().into(), (*size).to_owned()),
                ]);
            }
            (!declarations.is_empty()).then_some(Rule {
                selector,
                declarations,
            })
        });
        rules.collect()
    }

    /// The colors of these parts over each other, as one.
    fn cover(&self, parts: &[Part]) -> Color {
        parts.iter().fold(Color::TRANSPARENT, |above, part| {
            let mut color = self.own_background(*part);
            let is_unset = self.style(*part).get(Longhand::BackgroundColor).is_none();
            if *part == Part::ROOT_SPLIT && is_unset {
                color = self.variable("--background-primary").unwrap_or(color);
            }
            let alpha = above.alpha + color.alpha * (1. - above.alpha);
            if alpha == 0. {
                return above;
            }
            let share = above.alpha / alpha * 100.;
            let opaque = |color| Color { alpha: 1., ..color };
            Color {
                alpha,
                ..opaque(above).mix(opaque(color), share)
            }
        })
    }
}
