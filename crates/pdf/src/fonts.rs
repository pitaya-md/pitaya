//! Fonts for text whose font is not in the file. Latin text gets one that is built in. For Chinese,
//! Japanese and Korean the child reads a font of the system, from these places only.

use hayro::hayro_interpret::{
    InterpreterSettings,
    font::{FontData, FontQuery},
    hayro_cmap::CidFamily,
};
use std::{
    fs::File,
    io::Read,
    sync::{Arc, OnceLock},
};

type Resolver = Arc<dyn Fn(&FontQuery) -> Option<(FontData, u32)> + Send + Sync>;

const JAPANESE: &[&str] = &[
    "/System/Library/Fonts/ヒラギノ角ゴシック W3.ttc",
    "C:\\Windows\\Fonts\\YuGothR.ttc",
    "C:\\Windows\\Fonts\\msgothic.ttc",
];
const SIMPLIFIED_CHINESE: &[&str] = &[
    "/System/Library/Fonts/Hiragino Sans GB.ttc",
    "/System/Library/Fonts/STHeiti Light.ttc",
    "C:\\Windows\\Fonts\\msyh.ttc",
    "C:\\Windows\\Fonts\\simsun.ttc",
];
const TRADITIONAL_CHINESE: &[&str] = &[
    "/System/Library/Fonts/STHeiti Light.ttc",
    "C:\\Windows\\Fonts\\msjh.ttc",
];
const KOREAN: &[&str] = &[
    "/System/Library/Fonts/AppleSDGothicNeo.ttc",
    "C:\\Windows\\Fonts\\malgun.ttf",
];
const ALL_OF_THEM: &[&str] = &[
    "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
    "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
    "/usr/share/fonts/google-noto-cjk/NotoSansCJK-Regular.ttc",
    "/System/Library/Fonts/Supplemental/Arial Unicode.ttf",
];

/// The fonts of [`Fonts::open`] that this system has. They are open from the start, because the child
/// opens nothing any more once it reads a PDF file.
#[derive(Clone)]
pub(crate) struct Fonts(Arc<[SystemFont]>);

struct SystemFont {
    place: &'static str,
    file: File,
    content: OnceLock<Option<FontData>>,
}

impl SystemFont {
    fn read(&self) -> Option<FontData> {
        let read = || {
            let mut content = Vec::new();
            (&self.file).read_to_end(&mut content).ok()?;
            Some(Arc::new(content) as FontData)
        };
        self.content.get_or_init(read).clone()
    }
}

impl Fonts {
    pub fn open() -> Self {
        let lists = [
            JAPANESE,
            SIMPLIFIED_CHINESE,
            TRADITIONAL_CHINESE,
            KOREAN,
            ALL_OF_THEM,
        ];
        let open = |&place: &&'static str| {
            Some(SystemFont {
                place,
                file: File::open(place).ok()?,
                content: OnceLock::new(),
            })
        };
        Self(lists.into_iter().flatten().filter_map(open).collect())
    }

    fn read(&self, places: &[&str]) -> Option<FontData> {
        let mut places = places.iter().chain(ALL_OF_THEM);
        places.find_map(|place| self.0.iter().find(|font| font.place == *place)?.read())
    }

    pub fn resolver(&self) -> Resolver {
        let built_in = InterpreterSettings::default().font_resolver;
        let fonts = self.clone();
        Arc::new(move |query| {
            let places = match query {
                FontQuery::Fallback(font) => {
                    let family = font.character_collection.as_ref();
                    match family.map(|collection| &collection.family) {
                        Some(CidFamily::AdobeJapan1) => JAPANESE,
                        Some(CidFamily::AdobeGB1) => SIMPLIFIED_CHINESE,
                        Some(CidFamily::AdobeCNS1) => TRADITIONAL_CHINESE,
                        Some(CidFamily::AdobeKorea1) => KOREAN,
                        _ => return built_in(query),
                    }
                }
                FontQuery::Standard(_) => return built_in(query),
            };
            match fonts.read(places) {
                Some(font) => Some((font, 0)),
                None => built_in(query),
            }
        })
    }
}
