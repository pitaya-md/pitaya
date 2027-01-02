//! The icons that a theme gives tasks, lists and callouts, as files.

use language::tr;
use std::{borrow::Cow, collections::HashMap};

use css::{
    ColorScheme, ComputedStyle, Content, ContentItem, FromCss, Keyword, Longhand, Match,
    PseudoElement, Resolver, Url, Value,
};
use icon_files::{IconError, IconFile, MOST_FILES};
use icons::IconName;
use markdown::callout_family;
use theme::IconPlace;

use super::{
    convert::environment,
    data_url,
    page::{CalloutElement, Element, Part},
    rules::Declaration,
};

const FOLDER: &str = "icons";
const CALLOUT_ICON: &str = "--callout-icon";
/// Types of callouts besides those of Obsidian.
const MOST_KINDS: usize = 64;

/// The types of callouts of Obsidian and their icons.
const CALLOUTS: [(&str, &str); 13] = [
    ("note", "lucide-pencil"),
    ("abstract", "lucide-clipboard-list"),
    ("info", "lucide-info"),
    ("todo", "lucide-check-circle-2"),
    ("tip", "lucide-flame"),
    ("success", "lucide-check"),
    ("question", "lucide-help-circle"),
    ("warning", "lucide-alert-triangle"),
    ("failure", "lucide-x"),
    ("danger", "lucide-zap"),
    ("bug", "lucide-bug"),
    ("example", "lucide-list"),
    ("quote", "quote-glyph"),
];

/// An icon of a theme that did not come along.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LeftOutIcon {
    pub place: IconPlace,
    pub reason: IconReason,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, thiserror::Error)]
pub enum IconReason {
    #[error("{}", tr!("the theme takes it from the internet"))]
    Online,
    #[error("{}", tr!("the theme names an icon that Pitaya does not have"))]
    Unknown,
    #[error("{}", tr!("it has more than one color"))]
    Colors,
    #[error("{}", tr!("the theme has too many icons"))]
    TooMany,
    #[error(transparent)]
    Refused(#[from] IconError),
}

#[derive(Default)]
pub(super) struct Icons {
    /// Their paths in the folder of the theme.
    pub files: Vec<(String, Vec<u8>)>,
    pub left_out: Vec<LeftOutIcon>,
}

/// Where a theme can have icons, which its rules tell before any page is resolved.
pub(super) struct IconSearch {
    looks_at_marks: bool,
    kinds: Vec<String>,
    /// The parts of a callout that say which icon it has, from the outside in.
    callout_parts: &'static [Part],
}

impl IconSearch {
    pub(super) fn new(resolver: &Resolver<'_>) -> Self {
        let mut search = Self {
            looks_at_marks: false,
            kinds: Vec::new(),
            callout_parts: &CALLOUT_PARTS[..1],
        };
        for rule in resolver.active_selectors() {
            let declares = |names: &[&str]| {
                let mut declarations = rule.declarations().iter();
                declarations.any(|declaration| names.contains(&declaration.name()))
            };
            let has_mask = declares(&MASKS);
            search.looks_at_marks |= has_mask || declares(&BACKGROUNDS);
            let is_of_callouts = CALLOUT_NAMES
                .iter()
                .any(|name| rule.selector().contains(name));
            if has_mask && is_of_callouts {
                search.callout_parts = &CALLOUT_PARTS;
            } else if !declares(&[CALLOUT_ICON]) {
                continue;
            }
            search.add_kinds(rule.selector());
        }
        // The rules come in no order, and a theme converts to the same files every time.
        if let Some(others) = search.kinds.get_mut(CALLOUTS.len()..) {
            others.sort_unstable();
        }
        search
    }

    fn add_kinds(&mut self, selector: &str) {
        if self.kinds.is_empty() {
            self.kinds = CALLOUTS.map(|(kind, _)| kind.to_owned()).into();
        }
        for rest in selector.split("[data-callout").skip(1) {
            let name = rest.trim_start_matches(['~', '*', '^', '$', '|']);
            let Some(name) = name.strip_prefix('=') else {
                continue;
            };
            let name = name.trim_start_matches(['"', '\'']);
            let is_part = |letter: char| letter.is_ascii_alphanumeric() || "-_".contains(letter);
            let end = name.find(|letter| !is_part(letter)).unwrap_or(name.len());
            let name = name[..end].to_ascii_lowercase();
            let has_room = self.kinds.len() < CALLOUTS.len() + MOST_KINDS;
            if has_room && !name.is_empty() && !self.kinds.contains(&name) {
                self.kinds.push(name);
            }
        }
    }

    /// The icons of a page, by their variables. Their addresses are those of the theme for Obsidian
    /// until [`take`] makes them files.
    pub(super) fn on_page(
        &self,
        resolver: &mut Resolver<'_>,
        page: Element<'_>,
        styles: &[ComputedStyle],
    ) -> Vec<Declaration> {
        let mut icons = Vec::new();
        if self.looks_at_marks {
            let mut find = |drawings: &[Drawing]| {
                let mut drawings = drawings.iter();
                drawings.find_map(|drawing| drawing.icon(resolver, page, styles))
            };
            let mut found: Vec<_> = MARKS
                .iter()
                .map(|(place, drawings)| (place.clone(), find(drawings)))
                .collect();
            let arrows = [CLOSED_ARROW, OPEN_ARROW].map(|arrow| find(&arrow));
            let mut folders = [CLOSED_FOLDER, OPEN_FOLDER].map(|folder| find(&folder));
            // Many themes draw a folder in the place of the arrow, which is not only turned then.
            let is_folder = arrows[0] != arrows[1] && folders == [None, None];
            if is_folder {
                folders = arrows;
            } else if arrows[0] == arrows[1] {
                found.push((IconPlace::Arrow, arrows[0].clone()));
            } else {
                found.extend(
                    [IconPlace::Arrow, IconPlace::OpenArrow]
                        .into_iter()
                        .zip(arrows),
                );
            }
            let [closed, open] = folders;
            let open = open.filter(|open| closed.as_ref() != Some(open));
            found.extend([(IconPlace::Folder, closed), (IconPlace::OpenFolder, open)]);
            let found = found.into_iter();
            icons.extend(
                found.filter_map(|(place, address)| Some((place.variable().into(), address?))),
            );
        }
        let own = self.kinds.iter().map(|kind| {
            let icon = self.callout_icon(resolver, page, styles, kind);
            (kind.as_str(), icon)
        });
        let own: Vec<_> = own.collect();
        let icon_of = |kind: &str| {
            let mut kinds = own.iter();
            kinds.find(|(own, _)| *own == kind)?.1.as_deref()
        };
        for (kind, icon) in &own {
            let Some(icon) = icon else {
                continue;
            };
            let default = default_icon(kind);
            let family = callout_family(kind);
            // A type without an icon of its own has the one of its family in Pitaya too.
            let is_known = match family == *kind {
                true => *icon == named(default),
                false => icon_of(family) == Some(icon),
            };
            if !is_known {
                let place = IconPlace::Callout((*kind).into());
                icons.push((place.variable().into(), icon.clone()));
            }
        }
        icons
    }

    /// The rules behind the icons of a page.
    pub(super) fn rules_of(&self, resolver: &mut Resolver<'_>, page: Element<'_>) -> Vec<u64> {
        let drawings = MARKS.iter().flat_map(|(_, drawings)| *drawings);
        let folders = [CLOSED_ARROW, OPEN_ARROW, CLOSED_FOLDER, OPEN_FOLDER];
        let drawings = drawings.chain(folders.iter().flatten());
        let marks = drawings.filter(|_| self.looks_at_marks);
        let marks = marks.map(|drawing| Element {
            part: drawing.part,
            ..page
        });
        let callouts = self.kinds.iter().flat_map(|kind| {
            let icon = default_icon(kind);
            self.callout_parts.iter().map(move |part| Element {
                part: *part,
                callout: Some(CalloutElement { kind, icon }),
                ..page
            })
        });
        let mut rules = Vec::new();
        for element in marks.chain(callouts) {
            for pseudo_element in [
                None,
                Some(PseudoElement::Before),
                Some(PseudoElement::After),
            ] {
                let matches = resolver.matches_of(&element, pseudo_element);
                rules.extend(matches.iter().map(Match::rule_key));
                rules.push(u64::MAX);
            }
        }
        rules
    }

    fn callout_icon(
        &self,
        resolver: &mut Resolver<'_>,
        page: Element<'_>,
        styles: &[ComputedStyle],
        kind: &str,
    ) -> Option<String> {
        let element = |part, icon| Element {
            part,
            callout: Some(CalloutElement { kind, icon }),
            ..page
        };
        let (callout, inside) = self.callout_parts.split_first()?;
        let around = callout.parent().map(|parent| &styles[parent.index()]);
        let mut style = resolver.resolve(&element(*callout, ""), around);
        let icon = style.variable(CALLOUT_ICON).map(str::trim);
        let icon = icon.unwrap_or(default_icon(kind)).to_owned();
        let mut mask = None;
        for &part in inside {
            let element = element(part, &icon);
            let matches = resolver.matches(&element);
            let mut layers = Vec::new();
            // Most parts only have colors and sizes, which take longer to resolve than to find.
            if matches.iter().any(can_set_icon) {
                style = resolver.cascade(&matches, Some(&style));
                layers.push(style.clone());
            }
            for inserted in [PseudoElement::Before, PseudoElement::After] {
                let matches = resolver.matches_of(&element, Some(inserted));
                if matches.iter().any(can_set_icon) {
                    let inserted = resolver.cascade(&matches, Some(&style));
                    layers.extend(is_drawn(&inserted).then_some(inserted));
                }
            }
            let own = layers
                .iter()
                .find_map(|style| url(style, Longhand::MaskImage));
            mask = own.cloned().or(mask);
        }
        if let Some(mask) = mask {
            return Some(mask.to_string());
        }
        let environment = environment(page.scheme);
        if let Some(address) = Option::<Url>::from_css(&icon, &environment) {
            return address.map(|address| address.to_string());
        }
        let name = match Content::from_css(&icon, &environment) {
            Some(Content::Items(items)) => match &items[..] {
                [ContentItem::Text(text)] if text.trim_start().starts_with("<svg") => {
                    let address = format!("data:image/svg+xml,{}", text.replace('%', "%25"));
                    return Some(Url::new(address).to_string());
                }
                [ContentItem::Text(text)] => text.to_string(),
                _ => return None,
            },
            _ => icon.clone(),
        };
        let is_name = |letter: char| letter.is_ascii_alphanumeric() || letter == '-';
        (!name.is_empty() && name.chars().all(is_name)).then(|| named(&name))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Layer {
    /// The part itself.
    Own,
    Before,
    After,
}

/// A part of the page that can have an icon, and where in it, the likeliest first.
#[derive(Clone, Copy)]
struct Drawing {
    part: Part,
    masks: &'static [Layer],
    backgrounds: &'static [Layer],
}

impl Drawing {
    /// Around a box, a mask of its own would cut the box.
    const fn in_box(part: Part) -> Self {
        Self {
            part,
            masks: &[Layer::After, Layer::Before],
            backgrounds: &[Layer::Own, Layer::After, Layer::Before],
        }
    }

    const fn before(part: Part) -> Self {
        Self {
            part,
            masks: &[Layer::Before],
            backgrounds: &[Layer::Before],
        }
    }

    const fn anywhere(part: Part) -> Self {
        const ALL: &[Layer] = &[Layer::Own, Layer::Before, Layer::After];
        Self {
            part,
            masks: ALL,
            backgrounds: ALL,
        }
    }

    fn icon(
        &self,
        resolver: &mut Resolver<'_>,
        page: Element<'_>,
        styles: &[ComputedStyle],
    ) -> Option<String> {
        let element = Element {
            part: self.part,
            ..page
        };
        let own = &styles[self.part.index()];
        let inserted = [PseudoElement::Before, PseudoElement::After].map(|inserted| {
            let matches = resolver.matches_of(&element, Some(inserted));
            let can_have_icon = matches.iter().any(can_set_icon);
            let style = can_have_icon.then(|| resolver.cascade(&matches, Some(own)));
            style.filter(is_drawn)
        });
        let find = |layers: &[Layer], property| {
            layers.iter().find_map(|layer| {
                let style = match layer {
                    Layer::Own => Some(own),
                    Layer::Before => inserted[0].as_ref(),
                    Layer::After => inserted[1].as_ref(),
                };
                url(style?, property)
            })
        };
        let icon = find(self.masks, Longhand::MaskImage)
            .or_else(|| find(self.backgrounds, Longhand::BackgroundImage));
        icon.map(Url::to_string)
    }
}

const MARKS: [(IconPlace, &[Drawing]); 4] = [
    (IconPlace::OpenTask, &[Drawing::in_box(Part::CHECKBOX)]),
    (
        IconPlace::DoneTask,
        &[Drawing::in_box(Part::CHECKED_CHECKBOX)],
    ),
    (IconPlace::Bullet, &[Drawing::in_box(Part::BULLET)]),
    (
        IconPlace::File,
        &[
            Drawing::before(Part::ROW_NAME),
            Drawing::before(Part::ROW_TITLE),
        ],
    ),
];
const CLOSED_FOLDER: [Drawing; 2] = [
    Drawing::before(Part::CLOSED_FOLDER_NAME),
    Drawing::before(Part::CLOSED_FOLDER_TITLE),
];
const OPEN_FOLDER: [Drawing; 2] = [
    Drawing::before(Part::OPEN_FOLDER_NAME),
    Drawing::before(Part::OPEN_FOLDER_TITLE),
];
const CLOSED_ARROW: [Drawing; 2] = [
    Drawing::anywhere(Part::CLOSED_FOLDER_ARROW_SVG),
    Drawing::anywhere(Part::CLOSED_FOLDER_ARROW),
];
const OPEN_ARROW: [Drawing; 2] = [
    Drawing::anywhere(Part::OPEN_FOLDER_ARROW_SVG),
    Drawing::anywhere(Part::OPEN_FOLDER_ARROW),
];

const MASKS: [&str; 3] = ["mask", "-webkit-mask", "mask-image"];
pub(super) const BACKGROUNDS: [&str; 2] = ["background", "background-image"];

/// What a selector for the icon of a callout has in it.
const CALLOUT_NAMES: [&str; 2] = ["callout", "lucide-"];

/// From the outside in.
const CALLOUT_PARTS: [Part; 4] = [
    Part::NOTE_CALLOUT,
    Part::CALLOUT_TITLE,
    Part::CALLOUT_ICON,
    Part::CALLOUT_SVG,
];

fn default_icon(kind: &str) -> &'static str {
    let family = callout_family(kind);
    let own = CALLOUTS.iter().find(|(kind, _)| *kind == family);
    own.map_or(CALLOUTS[0].1, |(_, icon)| icon)
}

/// The address that stands for an icon of Lucide.
fn named(icon: &str) -> String {
    Url::new(format!("lucide-{}", icon.trim_start_matches("lucide-"))).to_string()
}

/// Whether a rule has a picture or a variable that one can come from.
pub(super) fn can_set_icon(rule: &Match<'_>) -> bool {
    let mut declarations = rule.declarations().iter();
    declarations.any(|declaration| {
        declaration.is_custom_property()
            || MASKS.contains(&declaration.name())
            || BACKGROUNDS.contains(&declaration.name())
    })
}

/// Whether something inserted before or after a part can be seen.
pub(super) fn is_drawn(style: &ComputedStyle) -> bool {
    let is_there = matches!(
        style.get(Longhand::Content),
        Some(Value::Content(Content::Items(_)))
    );
    let is_hidden = matches!(
        style.get(Longhand::Display),
        Some(Value::Keyword(Keyword::None))
    ) || matches!(
        style.get(Longhand::Visibility),
        Some(Value::Keyword(Keyword::Hidden))
    ) || matches!(style.get(Longhand::Opacity), Some(Value::Number(opacity)) if *opacity == 0.);
    is_there && !is_hidden
}

pub(super) fn url(style: &ComputedStyle, property: Longhand) -> Option<&Url> {
    match style.get(property) {
        Some(Value::Url(url)) => Some(url),
        _ => None,
    }
}

/// Makes files of the icons in the converted stylesheets, which then name those. An icon that cannot
/// come along leaves the one of Pitaya in its place.
pub(super) fn take(stylesheets: &mut [String; 2]) -> Icons {
    let mut icons = Icons::default();
    let mut known: HashMap<String, Result<String, IconReason>> = HashMap::new();
    for stylesheet in stylesheets {
        let lines = stylesheet.split_inclusive('\n');
        let lines = lines.filter_map(|line| {
            let Some((name, value)) = declared_icon(line) else {
                return Some(Cow::Borrowed(line));
            };
            let icon = known
                .entry(value.to_owned())
                .or_insert_with(|| icons.add(&name, value));
            match icon {
                Ok(icon) => Some(format!("\t{}: {icon};\n", name.variable()).into()),
                Err(reason) => {
                    let left_out = LeftOutIcon {
                        place: name,
                        reason: *reason,
                    };
                    if !icons.left_out.contains(&left_out) {
                        icons.left_out.push(left_out);
                    }
                    None
                }
            }
        });
        *stylesheet = without_done_marks(&lines.collect::<String>());
    }
    icons
}

/// Themes also hide the mark of an open task in ways that are not read here, such as a clip that
/// opens when the task is done. So an open task never takes the icon of a done one.
fn without_done_marks(stylesheet: &str) -> String {
    let of = |wanted: IconPlace| {
        let icons = stylesheet.lines().filter_map(declared_icon);
        icons.filter_map(move |(place, value)| (place == wanted).then_some(value))
    };
    let done: Vec<_> = of(IconPlace::DoneTask).collect();
    let lines = stylesheet.split_inclusive('\n').filter(|line| {
        !matches!(declared_icon(line), Some((IconPlace::OpenTask, value)) if done.contains(&value))
    });
    lines.collect()
}

/// The place and the address of a line that sets an icon.
fn declared_icon(line: &str) -> Option<(IconPlace, &str)> {
    let (name, value) = line.trim().strip_suffix(';')?.split_once(": ")?;
    let place = IconPlace::of_variable(name)?;
    value.starts_with("url(").then_some((place, value))
}

impl Icons {
    /// The value that stands for the icon in the converted stylesheet.
    fn add(&mut self, place: &IconPlace, value: &str) -> Result<String, IconReason> {
        let address = Option::<Url>::from_css(value, &environment(ColorScheme::Light)).flatten();
        let address = address.ok_or(IconError::Broken)?;
        let address = address.as_str();
        if address.starts_with("lucide-") {
            let is_known = IconName::from_lucide(address).is_some();
            return is_known.then(|| address.into()).ok_or(IconReason::Unknown);
        }
        let icon = read(address)?;
        if !icon.has_one_color() {
            return Err(IconReason::Colors);
        }
        let bytes = icon.bytes();
        if let Some((path, _)) = self.files.iter().find(|(_, own)| own[..] == bytes[..]) {
            return Ok(Url::new(path.as_str()).to_string());
        }
        if self.files.len() == MOST_FILES {
            return Err(IconReason::TooMany);
        }
        let variable = place.variable();
        let name = variable.trim_start_matches('-').trim_end_matches("-icon");
        let path = format!("{FOLDER}/{name}-{}.svg", self.files.len() + 1);
        let address = Url::new(path.as_str()).to_string();
        self.files.push((path, bytes.to_vec()));
        Ok(address)
    }
}

fn read(address: &str) -> Result<IconFile, IconReason> {
    if is_online(address) {
        return Err(IconReason::Online);
    }
    let bytes = data_url::read(address).ok_or(IconError::Broken)?;
    Ok(IconFile::read(&with_namespace(bytes))?)
}

pub(super) fn is_online(address: &str) -> bool {
    ["http:", "https:", "//"].iter().any(|start| {
        let own = address.get(..start.len());
        own.is_some_and(|own| own.eq_ignore_ascii_case(start))
    })
}

/// Inside of a page, as in `--callout-icon`, an SVG does not have to say that it is one.
fn with_namespace(icon: Vec<u8>) -> Vec<u8> {
    let Ok(text) = str::from_utf8(&icon) else {
        return icon;
    };
    match text.split_once("<svg") {
        Some((before, rest)) if !text.contains("xmlns=") => {
            format!(r#"{before}<svg xmlns="http://www.w3.org/2000/svg"{rest}"#).into_bytes()
        }
        _ => icon,
    }
}
