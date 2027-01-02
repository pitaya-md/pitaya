use std::{hash::Hash, sync::Arc};

use css::{Color, ColorScheme, FontFamilies, FontFamily, LineHeight};
use icons::IconName;
use markdown::{ListKind, callout_family};
use note_style::{
    CalloutStyle, CheckboxLook, Corners, Fill, ItemMarker, LineBorder, LineStyle, Mark, NoteStyle,
    Sides,
};
use note_text::{CalloutKind, CodeLook, LineLook, Token};
use parking_lot::Mutex;
use plugin_looks::{Classes, DeclaredCallout, Looks, Run, callout_types};
use rustc_hash::FxHashMap;
use serde_json::Value;
use settings::AppearanceSettings;
use theme::{
    CalloutTypes, FontFinder, FoundFont, IconPlace, LineLook as Stroke, Slant, TextLook, TextStyle,
    Theme, ThemeIcon,
};
use theme_settings::theme_for;

use crate::{
    note_embed::Embeds,
    note_icon::NoteIcon,
    themes::{parse, read_appearance},
};

/// What `normal` stands for, in multiples of the font size.
const NORMAL_LINE_HEIGHT: f32 = 1.2;

/// How far a box goes beyond its text, for each box that is around it. A phone has no room for the
/// padding of a theme, so the text of a box starts where the text around it does.
const BOX_OUTSETS: [f32; 3] = [8., 4., 2.];
/// How far the background of a text may go into the space beside it, in multiples of the font size.
const MOST_OUTSET: f32 = 0.15;
/// In multiples of the font size. Four such columns fit on a phone.
const SHRUNK_COLUMN: f32 = 5.;

/// How notes look under a theme. Colors are `0xAARRGGBB`, and lengths are in pixels that do not
/// depend on the density of the screen.
#[derive(uniffi::Object)]
pub struct NoteLook {
    /// Whether notes show as their files have them, with only the text in its look.
    pub(crate) is_source: bool,
    style: NoteStyle,
    theme: Theme,
    text_styles: Mutex<Styles<TextKey, NoteTextStyle>>,
    line_styles: Mutex<Styles<LineKey, NoteLineStyle>>,
    callout_titles: Mutex<Styles<CalloutKey, NoteCalloutTitle>>,
    /// The types that plugins declare. Their looks come after those of the theme in the style.
    pub(crate) callout_types: CalloutTypes,
    added: Mutex<Added>,
    added_texts: Mutex<Styles<(u32, TextKey), NoteAddedText>>,
    pub(crate) embeds: Embeds,
}

/// What plugins show in notes, by number.
struct Added {
    looks: Looks,
    of_classes: Vec<(Classes, TextLook)>,
    texts: Vec<Arc<[Run]>>,
}

/// A text that a plugin shows in place of a part of the source.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct NoteAddedText {
    pub runs: Vec<NoteAddedRun>,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct NoteAddedRun {
    pub text: String,
    /// For [`NoteLook::text_styles`].
    pub style: u32,
}

/// The manifest of a community theme with its stylesheet for the wanted variant.
#[derive(Clone, Debug, uniffi::Record)]
pub struct CommunityTheme {
    pub manifest: String,
    pub stylesheet: String,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct NoteTextStyle {
    /// From the most wanted one on. Names such as `monospace` and `system-ui` stand for a font of
    /// the system.
    pub families: Vec<String>,
    pub size: f32,
    /// From 1 to 1000, where 400 is normal.
    pub weight: f32,
    pub is_italic: bool,
    pub color: u32,
    pub background: Option<u32>,
    pub corner_radius: f32,
    /// How far the background goes beyond both ends of the text, without taking room.
    pub outset: f32,
    /// A line around the background.
    pub border: Option<u32>,
    /// How far the text stands above its row, or below it when negative.
    pub rise: f32,
    pub underline: Option<NoteStroke>,
    pub strikethrough: Option<NoteStroke>,
    pub is_link: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct NoteStroke {
    pub thickness: f32,
    pub color: u32,
    pub is_wavy: bool,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct NoteLineStyle {
    /// Of each row of the line. Zero for a line that is not shown.
    pub row_height: f32,
    pub space_above: f32,
    pub space_below: f32,
    /// Where the first row starts.
    pub first_indent: f32,
    /// Where the rows after it start.
    pub indent: f32,
    /// From the outermost one on.
    pub boxes: Vec<NoteBox>,
    pub button: Option<NoteLineButton>,
    /// Whether a row is as high as the highest embed in it.
    pub has_embeds: bool,
}

/// At the end of a line.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum NoteLineButton {
    /// Copies the code below it. The name shows before the button, and can be empty.
    Copy { language: String },
    /// Opens the lines that are folded after it.
    Unfold,
}

/// What is behind the text of a line. Lines that follow each other draw one box together.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct NoteBox {
    /// From the left edge of the page to the box.
    pub left: f32,
    /// How far the box goes beyond the right edge of the page.
    pub beyond: f32,
    /// How much of the space above the line is outside of the box.
    pub above: f32,
    pub below: f32,
    pub background: Option<u32>,
    pub corners: NoteCorners,
    pub border: Option<NoteBorder>,
    /// Along the left edge.
    pub bar: Option<NoteBar>,
}

#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct NoteCorners {
    pub top_left: f32,
    pub top_right: f32,
    pub bottom_right: f32,
    pub bottom_left: f32,
}

/// A line inside the edge of a box.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct NoteBorder {
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub left: f32,
    pub color: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct NoteBar {
    pub width: f32,
    pub color: u32,
}

/// What a callout shows in place of its type.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct NoteCalloutTitle {
    pub icon: NoteIcon,
    /// Shows after the icon whether the callout is folded, when it can be.
    pub fold: Option<NoteIcon>,
    /// Of both icons.
    pub icon_size: f32,
    /// After each icon, and after the label.
    pub gap: f32,
    pub color: u32,
    /// For a callout without a title of its own.
    pub label: Option<String>,
    /// For [`NoteLook::text_styles`].
    pub label_style: u32,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct NotePage {
    pub background: u32,
    pub caret: u32,
    pub selection: u32,
    pub search_match: u32,
    pub selected_search_match: u32,
    pub max_text_width: f32,
    pub bullet: u32,
    pub bullet_size: f32,
    pub checkbox_size: f32,
    pub to_do: NoteCheckbox,
    pub done: NoteCheckbox,
    pub rule: u32,
    pub rule_width: f32,
    pub copy: NoteIcon,
    /// Also as large and in the color of the one that copies.
    pub unfold: NoteIcon,
    pub copy_size: f32,
    pub copy_label_size: f32,
    /// Of the button that copies code, and of the name of the language.
    pub copy_color: u32,
    pub card: NoteCard,
    /// Of a picture whose source gives no size.
    pub max_picture_height: f32,
    /// Above and below a picture.
    pub picture_gap: f32,
    pub table: NoteTableLook,
}

/// The room around the text of each cell, and what is behind it.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct NoteTableLook {
    pub padding_top: f32,
    pub padding_right: f32,
    pub padding_bottom: f32,
    pub padding_left: f32,
    pub min_column: f32,
    /// How far a column with more text shrinks before the table gets wider than the page.
    pub shrunk_column: f32,
    /// Under each row but the last.
    pub separator: u32,
    pub separator_width: f32,
    pub header: Option<u32>,
    pub row: Option<u32>,
}

/// Stands for an embedded note, or for a picture that cannot show.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct NoteCard {
    pub background: u32,
    pub text: u32,
    /// Of a picture too.
    pub radius: f32,
    /// Beside its text.
    pub padding: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct NoteCheckbox {
    pub fill: u32,
    pub border: u32,
    pub border_width: f32,
    pub radius: f32,
    /// The color of what is in the box.
    pub mark: u32,
}

/// What a line is, for its look.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum LineLayer {
    Heading(usize),
    Quote,
    Code {
        look: CodeLayer,
        place: usize,
    },
    Callout {
        known: Option<usize>,
        place: usize,
    },
    Item {
        is_numbered: bool,
        marker: ItemMarker,
        outer: Option<ItemMarker>,
        is_first: bool,
    },
    TableHeader,
    TableRow,
    /// The line has a picture, which can be higher than a row.
    Embed,
}

impl LineLayer {
    pub fn is_code(&self) -> bool {
        matches!(self, Self::Code { .. })
    }

    pub fn is_table(&self) -> bool {
        matches!(self, Self::TableHeader | Self::TableRow)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum CodeLayer {
    Text,
    Fence,
    Added,
    Removed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum TextLayer {
    Mark {
        mark: Mark,
        heading_level: usize,
    },
    CalloutTitle(Option<usize>),
    Token(Token),
    /// The look of a class of a plugin, by its number.
    Class(u32),
}

/// The layers of a stretch of text, where later ones win.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) struct TextKey {
    pub lines: Vec<LineLayer>,
    pub marks: Vec<TextLayer>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) struct LineKey {
    pub layers: Vec<LineLayer>,
    pub is_hidden: bool,
    pub button: Option<LineButton>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum LineButton {
    Copy(Box<str>),
    Unfold,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct CalloutKey {
    name: Box<str>,
    has_title: bool,
    is_folded: Option<bool>,
}

/// Every style that a note needed, by number.
pub(crate) struct Styles<K, S> {
    numbers: FxHashMap<K, u32>,
    styles: Vec<S>,
}

impl<K: Eq + Hash, S: PartialEq> Styles<K, S> {
    pub fn new() -> Mutex<Self> {
        Mutex::new(Self {
            numbers: FxHashMap::default(),
            styles: Vec::new(),
        })
    }

    /// Number 0 is the style of plain text.
    fn with_plain(plain: S) -> Mutex<Self>
    where
        K: Default,
    {
        Mutex::new(Self {
            numbers: FxHashMap::from_iter([(K::default(), 0)]),
            styles: vec![plain],
        })
    }

    pub fn after(&self, first: u32) -> Vec<S>
    where
        S: Clone,
    {
        self.styles.iter().skip(first as usize).cloned().collect()
    }

    pub fn number(&mut self, key: K, style: impl FnOnce(&K) -> S) -> u32 {
        if let Some(number) = self.numbers.get(&key) {
            return *number;
        }
        let style = style(&key);
        let index = self.styles.iter().position(|other| *other == style);
        let index = index.unwrap_or_else(|| {
            self.styles.push(style);
            self.styles.len() - 1
        });
        self.numbers.insert(key, index as u32);
        index as u32
    }
}

#[uniffi::export]
impl NoteLook {
    /// `appearance` is that part of `app.json`. What cannot be read gives way to the standard look,
    /// because a note without a look would not show at all. `callouts` are the types that plugins
    /// declare, as JSON.
    #[uniffi::constructor]
    pub fn new(
        appearance: &str,
        community: Option<CommunityTheme>,
        is_dark: bool,
        is_source: bool,
        callouts: &str,
    ) -> Self {
        let appearance = read_appearance(appearance).unwrap_or_else(|error| {
            log::error!("a note shows without the appearance of the vault: {error}");
            AppearanceSettings::default()
        });
        let manifest = community.as_ref().and_then(|theme| {
            let manifest = parse(&theme.manifest);
            manifest
                .inspect_err(|error| log::error!("a note shows without its theme: {error}"))
                .ok()
        });
        let chosen = manifest.as_ref().zip(community.as_ref());
        let chosen = chosen.map(|(manifest, theme)| (manifest, &*theme.stylesheet));
        let scheme = match is_dark {
            true => ColorScheme::Dark,
            false => ColorScheme::Light,
        };
        let theme = theme_for(&appearance, chosen, scheme);
        let mut style = NoteStyle::new(&theme, &WantedFonts, false);
        let declared = serde_json::from_str(callouts).unwrap_or_else(|error| {
            log::error!("a note shows without the callouts of plugins: {error}");
            Value::Null
        });
        let callout_types = callout_types(&DeclaredCallout::all(&declared), &theme);
        add_callouts(&mut style, &callout_types);
        Self {
            is_source,
            text_styles: Styles::with_plain(text_style(&style, &theme, &TextKey::default())),
            line_styles: Styles::with_plain(line_style(&style, &LineKey::default(), is_source)),
            callout_titles: Styles::new(),
            callout_types,
            added: Mutex::new(Added {
                looks: Looks::new(&theme),
                of_classes: Vec::new(),
                texts: Vec::new(),
            }),
            added_texts: Styles::new(),
            embeds: Embeds::new(),
            style,
            theme,
        }
    }

    pub fn page(&self) -> NotePage {
        let NoteStyle {
            page, parts, table, ..
        } = &self.style;
        NotePage {
            background: argb(page.color),
            caret: argb(page.caret),
            selection: argb(page.selection),
            search_match: argb(page.search_match),
            selected_search_match: argb(page.selected_search_match),
            max_text_width: page.max_text_width,
            bullet: argb(parts.bullet),
            bullet_size: parts.bullet_size,
            checkbox_size: parts.checkbox_size,
            to_do: NoteCheckbox::from(&parts.to_do),
            done: NoteCheckbox::from(&parts.done),
            rule: argb(parts.rule),
            rule_width: parts.hairline,
            copy: NoteIcon::new(IconName::Copy),
            unfold: NoteIcon::new(IconName::ChevronRight),
            copy_size: parts.icon_size,
            copy_label_size: parts.label_size,
            copy_color: argb(parts.faint),
            card: NoteCard {
                background: argb(parts.card),
                text: argb(parts.card_text),
                radius: parts.radius,
                padding: parts.icon_size / 2.,
            },
            max_picture_height: parts.max_image_height,
            picture_gap: parts.icon_size / 4.,
            table: NoteTableLook {
                padding_top: table.padding.top,
                padding_right: table.padding.right,
                padding_bottom: table.padding.bottom,
                padding_left: table.padding.left,
                min_column: table.min_column_width,
                shrunk_column: self.style.page.font_size * SHRUNK_COLUMN,
                separator: argb(table.separator),
                separator_width: table.separator_width,
                header: table.header_background.map(argb),
                row: table.row_background.map(argb),
            },
        }
    }

    /// The text styles from number `first` on. New ones come as notes need them, and a number never
    /// changes its style.
    pub fn text_styles(&self, first: u32) -> Vec<NoteTextStyle> {
        self.text_styles.lock().after(first)
    }

    /// The same for the styles of lines.
    pub fn line_styles(&self, first: u32) -> Vec<NoteLineStyle> {
        self.line_styles.lock().after(first)
    }

    /// The same for what callouts show in place of their types.
    pub fn callout_titles(&self, first: u32) -> Vec<NoteCalloutTitle> {
        self.callout_titles.lock().after(first)
    }

    /// The same for the texts that plugins show.
    pub fn added_texts(&self, first: u32) -> Vec<NoteAddedText> {
        self.added_texts.lock().after(first)
    }
}

impl NoteLook {
    pub(crate) fn theme(&self) -> &Theme {
        &self.theme
    }

    pub(crate) fn background(&self) -> Color {
        self.style.page.color
    }

    pub(crate) fn text_number(&self, key: TextKey) -> u32 {
        let mut styles = self.text_styles.lock();
        styles.number(key, |key| {
            let mut style = text_style(&self.style, &self.theme, key);
            for layer in &key.marks {
                if let TextLayer::Class(number) = layer {
                    add_look(
                        &mut style,
                        &self.added.lock().of_classes[*number as usize].1,
                    );
                }
            }
            style
        })
    }

    pub(crate) fn class_layer(&self, classes: &Classes) -> TextLayer {
        let mut added = self.added.lock();
        let Added {
            looks, of_classes, ..
        } = &mut *added;
        let known = of_classes.iter().position(|(known, _)| known == classes);
        TextLayer::Class(known.unwrap_or_else(|| {
            of_classes.push((classes.clone(), looks.get(classes).clone()));
            of_classes.len() - 1
        }) as u32)
    }

    /// Numbers what a plugin shows, for [`Self::added_text_number`].
    pub(crate) fn added_number(&self, runs: &[Run]) -> u32 {
        let texts = &mut self.added.lock().texts;
        let known = texts.iter().position(|known| **known == *runs);
        known.unwrap_or_else(|| {
            texts.push(runs.into());
            texts.len() - 1
        }) as u32
    }

    /// The text with that number in the place of a text with this key.
    pub(crate) fn added_text_number(&self, added: u32, around: TextKey) -> u32 {
        let mut texts = self.added_texts.lock();
        texts.number((added, around), |(added, around)| {
            let runs = self.added.lock().texts[*added as usize].clone();
            let runs = runs.iter().map(|run| {
                let mut key = around.clone();
                let heading_level = key.lines.iter().find_map(|line| match line {
                    LineLayer::Heading(level) => Some(*level),
                    _ => None,
                });
                let mark = |mark| TextLayer::Mark {
                    mark,
                    heading_level: heading_level.unwrap_or_default(),
                };
                key.marks
                    .extend(run.is_code.then(|| mark(Mark::InlineCode)));
                key.marks
                    .extend(run.href.is_some().then(|| mark(Mark::Link)));
                let classes = run.classes.as_ref();
                key.marks
                    .extend(classes.map(|classes| self.class_layer(classes)));
                NoteAddedRun {
                    text: run.text.to_string(),
                    style: self.text_number(key),
                }
            });
            NoteAddedText {
                runs: runs.collect(),
            }
        })
    }

    pub(crate) fn line_number(&self, key: LineKey) -> u32 {
        let mut styles = self.line_styles.lock();
        styles.number(key, |key| line_style(&self.style, key, self.is_source))
    }

    /// The size and the color of the text in a line with these layers, and the height of its rows.
    pub(crate) fn plain_text(&self, lines: &[LineLayer]) -> (f32, Color, f32) {
        let text = text_of_line(&self.style, lines);
        let (size, row_height) = size_and_row_height(&self.style, &text);
        (size, text.color.unwrap_or(Color::BLACK), row_height)
    }

    pub(crate) fn callout_title_number(
        &self,
        kind: &CalloutKind,
        has_title: bool,
        is_folded: Option<bool>,
    ) -> u32 {
        let key = CalloutKey {
            name: kind.name().into(),
            has_title,
            is_folded,
        };
        let mut styles = self.callout_titles.lock();
        styles.number(key, |_| {
            let known = self.callout(kind);
            let callout = known.map_or(&self.style.note, |known| &self.style.callouts[known].1);
            let own = self
                .theme
                .icons
                .get(&IconPlace::Callout(kind.name().into()));
            let icon = match own {
                Some(ThemeIcon::Named(icon)) => *icon,
                // Nothing reads the files of a theme on the phone yet.
                Some(ThemeIcon::File(_)) | None => kind.icon(),
            };
            let icon_size = self.style.parts.icon_size;
            NoteCalloutTitle {
                icon: NoteIcon::new(icon),
                fold: is_folded.map(|is_folded| {
                    NoteIcon::new(match is_folded {
                        true => IconName::ChevronRight,
                        false => IconName::ChevronDown,
                    })
                }),
                icon_size,
                gap: icon_size / 2.,
                color: argb(callout.color),
                label: (!has_title).then(|| kind.label().to_string()),
                label_style: self.text_number(TextKey {
                    lines: Vec::new(),
                    marks: vec![TextLayer::CalloutTitle(known)],
                }),
            }
        })
    }

    pub(crate) fn callout(&self, kind: &CalloutKind) -> Option<usize> {
        let named = |name: &str| {
            let mut callouts = self.style.callouts.iter();
            callouts.position(|(known, _)| **known == *name)
        };
        named(kind.name()).or_else(|| named(kind.known_as()))
    }

    pub(crate) fn line_layer(&self, look: &LineLook) -> LineLayer {
        let place = note_style::BoxLines::place;
        match look {
            LineLook::Heading(level) => LineLayer::Heading(*level),
            LineLook::Quote => LineLayer::Quote,
            LineLook::Code {
                look,
                is_first,
                is_last,
            } => LineLayer::Code {
                look: match look {
                    CodeLook::Text => CodeLayer::Text,
                    CodeLook::Fence => CodeLayer::Fence,
                    CodeLook::Added => CodeLayer::Added,
                    CodeLook::Removed => CodeLayer::Removed,
                },
                place: place(*is_first, *is_last),
            },
            LineLook::Callout {
                kind,
                is_first,
                is_last,
            } => LineLayer::Callout {
                known: self.callout(kind),
                place: place(*is_first, *is_last),
            },
            LineLook::Item {
                list,
                marker,
                outer,
                is_first,
            } => LineLayer::Item {
                is_numbered: *list != ListKind::Bullet,
                marker: *marker,
                outer: *outer,
                is_first: *is_first,
            },
            LineLook::TableHeader => LineLayer::TableHeader,
            LineLook::TableRow => LineLayer::TableRow,
        }
    }
}

/// Adds the looks of the types of plugins, with what they change of the theme.
fn add_callouts(style: &mut NoteStyle, types: &CalloutTypes) {
    let find = |callouts: &[(Box<str>, CalloutStyle)], name: &str| {
        callouts.iter().rposition(|(known, _)| **known == *name)
    };
    let mut added = Vec::new();
    for (name, declared) in types {
        let family = callout_family(&declared.name);
        let mut base = [&**name, &*declared.name, family].into_iter();
        let base = base.find_map(|name| find(&style.callouts, name));
        let base = base.map_or(&style.note, |known| &style.callouts[known].1);
        added.push((name.clone(), base.declared_as(declared)));
    }
    if let Some(note) = types.get("note") {
        style.note = style.note.declared_as(note);
    }
    for (name, look) in added {
        match find(&style.callouts, &name) {
            Some(known) => style.callouts[known].1 = look,
            None => style.callouts.push((name, look)),
        }
    }
}

/// Which fonts there are is for the system to say, so this keeps all that the theme asks for.
struct WantedFonts;

impl FontFinder for WantedFonts {
    fn find(&self, families: &FontFamilies) -> FoundFont {
        let mut names = families.iter().map(|family| match family {
            FontFamily::Named(name) => name.to_string(),
            FontFamily::Generic(family) => family.name().to_owned(),
        });
        FoundFont {
            family: names.next().unwrap_or_default().into(),
            fallbacks: Arc::new(names.collect()),
        }
    }
}

/// The box of a line, or `None` for a look that only changes its text.
fn line_box(style: &NoteStyle, layer: LineLayer) -> Option<&LineStyle> {
    let callout = |known: Option<usize>| match known {
        Some(known) => &style.callouts[known].1,
        None => &style.note,
    };
    Some(match layer {
        LineLayer::Heading(level) => &style.headings[level.clamp(1, 6) - 1],
        LineLayer::Quote => &style.quote,
        LineLayer::Code { look, place } => {
            let lines = match look {
                CodeLayer::Text => &style.code,
                CodeLayer::Fence => &style.fenced_code,
                CodeLayer::Added => &style.added_code,
                CodeLayer::Removed => &style.removed_code,
            };
            lines.line(place & 1 != 0, place & 2 != 0)
        }
        LineLayer::Callout { known, place } => {
            callout(known).lines.line(place & 1 != 0, place & 2 != 0)
        }
        LineLayer::Item {
            is_numbered,
            marker,
            outer,
            is_first,
        } => {
            let items = match is_numbered {
                true => &style.numbered_items,
                false => &style.bullet_items,
            };
            let item = items.get(marker, outer);
            if is_first { &item.first } else { &item.rest }
        }
        LineLayer::TableHeader | LineLayer::TableRow | LineLayer::Embed => return None,
    })
}

/// The left padding of a box, without what its lines after the title have more.
fn box_lead(style: &NoteStyle, layer: LineLayer) -> f32 {
    let first = match layer {
        LineLayer::Callout { known, .. } => LineLayer::Callout { known, place: 1 },
        layer => layer,
    };
    line_box(style, first).map_or(0., |first| first.padding.left)
}

/// The look of the text that the layers of a line give it.
fn text_of_line(style: &NoteStyle, layers: &[LineLayer]) -> TextStyle {
    let mut text = style.page.text.clone();
    for layer in layers {
        text.refine(match layer {
            LineLayer::TableHeader => &style.table.header,
            LineLayer::TableRow => &style.table.cell,
            layer => match line_box(style, *layer) {
                Some(line) => &line.text,
                None => continue,
            },
        });
    }
    text
}

fn text_style(style: &NoteStyle, theme: &Theme, key: &TextKey) -> NoteTextStyle {
    let mut text = text_of_line(style, &key.lines).without_background();
    let mut over = note_style::MarkStyle::default();
    let mut is_link = false;
    for layer in &key.marks {
        match layer {
            TextLayer::Mark {
                mark,
                heading_level,
            } => {
                let mark = &style.marks[(*heading_level).min(6)][*mark as usize];
                text.refine(&mark.text);
                is_link |= mark.is_link;
                over.rise += mark.rise;
                if mark.text.background_color.is_some() {
                    over.corner_radius = mark.corner_radius;
                    over.outset = mark.outset;
                    over.border = mark.border;
                }
            }
            TextLayer::CalloutTitle(known) => {
                let callout = known.map_or(&style.note, |known| &style.callouts[known].1);
                text.refine(&callout.title);
            }
            TextLayer::Token(token) => {
                text.color = Some(token.color(&theme.tokens.semantic.syntax));
            }
            TextLayer::Class(_) => {}
        }
    }
    let color = text.color.unwrap_or(Color::BLACK);
    let stroke = |stroke: Option<Stroke>| {
        let stroke = stroke.filter(|stroke| stroke.thickness > 0.)?;
        Some(NoteStroke {
            thickness: stroke.thickness,
            color: argb(stroke.color.unwrap_or(color)),
            is_wavy: stroke.is_wavy,
        })
    };
    let families = text.family.iter().map(|family| family.to_string());
    let fallbacks = text
        .fallbacks
        .iter()
        .flat_map(|names| names.iter().cloned());
    let size = text.size.unwrap_or(style.page.font_size);
    NoteTextStyle {
        families: families.chain(fallbacks).collect(),
        size,
        weight: text.weight.unwrap_or(400.),
        is_italic: text.slant.is_some_and(|slant| slant != Slant::Upright),
        color: argb(color),
        background: text.background_color.map(argb),
        corner_radius: over.corner_radius,
        outset: over.outset.min(size * MOST_OUTSET),
        border: over.border.map(argb),
        rise: over.rise,
        underline: stroke(text.underline),
        strikethrough: stroke(text.strikethrough),
        is_link,
    }
}

/// Puts the look of a class over a style.
fn add_look(style: &mut NoteTextStyle, look: &TextLook) {
    if let Some(color) = look.color {
        style.color = argb(color);
    }
    if let Some(background) = look.background_color {
        style.background = Some(argb(background));
        style.corner_radius = look.corner_radius;
        style.border = None;
    }
    style.weight = look.weight.unwrap_or(style.weight);
    style.is_italic = look.is_italic.unwrap_or(style.is_italic);
    if let Some(line) = look.line {
        let stroke = Some(NoteStroke {
            thickness: 1.,
            color: line.color.map_or(style.color, argb),
            is_wavy: line.is_wavy,
        });
        match line.is_through {
            true => style.strikethrough = stroke,
            false => style.underline = stroke,
        }
    }
}

fn size_and_row_height(style: &NoteStyle, text: &TextStyle) -> (f32, f32) {
    let size = text.size.unwrap_or(style.page.font_size);
    let row_height = match text.line_height {
        Some(LineHeight::Px(height)) => height,
        Some(LineHeight::Number(times)) => size * times,
        Some(LineHeight::Normal) | None => size * NORMAL_LINE_HEIGHT,
    };
    (size, row_height)
}

fn line_style(style: &NoteStyle, key: &LineKey, is_source: bool) -> NoteLineStyle {
    let mut line = NoteLineStyle {
        row_height: 0.,
        space_above: 0.,
        space_below: 0.,
        first_indent: 0.,
        indent: 0.,
        boxes: Vec::new(),
        button: None,
        has_embeds: key.layers.contains(&LineLayer::Embed),
    };
    if key.is_hidden {
        return line;
    }
    line.button = key.button.as_ref().map(|button| match button {
        LineButton::Copy(language) => NoteLineButton::Copy {
            language: language.to_string(),
        },
        LineButton::Unfold => NoteLineButton::Unfold,
    });
    let text = text_of_line(style, &key.layers);
    (_, line.row_height) = size_and_row_height(style, &text);
    if is_source {
        return line;
    }
    let mut outsets = BOX_OUTSETS.into_iter();
    let mut hanging = 0.;
    for layer in &key.layers {
        let Some(own) = line_box(style, *layer) else {
            continue;
        };
        let has_edges = own.background.is_some() || own.border.is_some();
        let outset = match has_edges {
            true => outsets.next().unwrap_or_default(),
            false => 0.,
        };
        if has_edges || own.leading_bar.is_some() {
            line.boxes.push(NoteBox {
                left: line.first_indent - outset,
                beyond: outset,
                above: line.space_above,
                below: line.space_below,
                background: own.background.map(|fill| match fill {
                    Fill::Color(color) => argb(color),
                    Fill::Gradient(gradient) => argb(gradient.color_at(0.5)),
                }),
                corners: own.corners.into(),
                border: own.border.map(NoteBorder::from),
                bar: own.leading_bar.map(|bar| NoteBar {
                    width: bar.width,
                    color: argb(bar.color),
                }),
            });
        }
        line.space_above += own.padding.top;
        line.space_below += own.padding.bottom;
        line.first_indent += own.padding.left;
        if has_edges {
            line.first_indent -= box_lead(style, *layer);
        }
        hanging += own.hanging_indent;
    }
    line.indent = line.first_indent + hanging;
    line
}

impl From<&CheckboxLook> for NoteCheckbox {
    fn from(look: &CheckboxLook) -> Self {
        Self {
            fill: argb(look.fill),
            border: argb(look.border),
            border_width: look.border_width,
            radius: look.radius,
            mark: argb(look.mark),
        }
    }
}

impl From<Corners> for NoteCorners {
    fn from(corners: Corners) -> Self {
        Self {
            top_left: corners.top_left,
            top_right: corners.top_right,
            bottom_right: corners.bottom_right,
            bottom_left: corners.bottom_left,
        }
    }
}

impl From<LineBorder> for NoteBorder {
    fn from(border: LineBorder) -> Self {
        let Sides {
            top,
            right,
            bottom,
            left,
        } = border.widths;
        Self {
            top,
            right,
            bottom,
            left,
            color: argb(border.color),
        }
    }
}

pub(crate) fn argb(color: Color) -> u32 {
    let [red, green, blue, alpha] = color.to_rgba8();
    u32::from_be_bytes([alpha, red, green, blue])
}
