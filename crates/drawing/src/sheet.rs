use crate::{
    Drawing, Error, Svg,
    scene::{Element, File, Files, Shape, range_in, title_of},
    svg::{CANVAS, Cropped},
};
use serde::{
    Deserialize, Deserializer,
    de::{MapAccess, Visitor},
};
use serde_json::{Map, Value, json, value::RawValue};
use std::{
    collections::{HashMap, HashSet},
    fmt,
    ops::Range,
    sync::Arc,
};

/// The elements of a drawing that is being changed. A change makes a new sheet, and what did not
/// change is shared. An element that nobody touched is written back to the letter, also when this
/// version cannot read it.
#[derive(Clone, Debug)]
pub struct Sheet {
    pieces: Arc<[Piece]>,
    /// The background and the files, without elements.
    base: Arc<Drawing>,
}

#[derive(Clone, Debug)]
struct Piece {
    source: Arc<str>,
    element: Option<Arc<Element>>,
}

/// A part of the text of a drawing, and what comes in its place.
pub type Edit = (Range<usize>, String);

#[derive(Deserialize)]
struct RawEnvelope<'a> {
    #[serde(borrow, rename = "updatedAt")]
    updated_at: Option<&'a RawValue>,
    #[serde(borrow, default, deserialize_with = "present")]
    title: Option<&'a RawValue>,
    #[serde(borrow)]
    scene: &'a RawValue,
}

#[derive(Deserialize)]
struct RawScene<'a> {
    #[serde(borrow, default, deserialize_with = "present")]
    elements: Option<&'a RawValue>,
    #[serde(borrow, default, deserialize_with = "present")]
    files: Option<&'a RawValue>,
}

/// The members of an object in their order.
struct Members<'a>(Vec<(String, &'a RawValue)>);

impl<'de: 'a, 'a> Deserialize<'de> for Members<'a> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Visit;
        impl<'de> Visitor<'de> for Visit {
            type Value = Members<'de>;

            fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
                formatter.write_str("an object")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Members<'de>, A::Error> {
                let mut members = Vec::new();
                while let Some(member) = map.next_entry()? {
                    members.push(member);
                }
                Ok(Members(members))
            }
        }
        deserializer.deserialize_map(Visit)
    }
}

/// Also `null` is a value that a new one has to replace.
fn present<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<&'de RawValue>, D::Error> {
    <&RawValue>::deserialize(deserializer).map(Some)
}

impl Piece {
    fn new(source: &str) -> Self {
        let element = serde_json::from_str::<Element>(source).ok();
        Self {
            source: source.into(),
            element: element.filter(Element::is_shown).map(Arc::new),
        }
    }

    /// The file that it shows, also when this version cannot read the rest.
    fn file(&self) -> Option<String> {
        #[derive(Deserialize)]
        struct Image {
            #[serde(rename = "fileId")]
            file_id: Option<String>,
        }
        match &self.element {
            Some(element) => match &element.shape {
                Shape::Image { file_id, .. } => file_id.clone(),
                _ => None,
            },
            None => serde_json::from_str::<Image>(&self.source).ok()?.file_id,
        }
    }

    fn id(&self) -> Option<&str> {
        let id = self.element.as_ref()?.id.as_str();
        (!id.is_empty()).then_some(id)
    }
}

/// The smallest edit that leads from one text to the other.
fn smallest(before: &str, after: &str, start: usize) -> Option<Edit> {
    if before == after {
        return None;
    }
    let same = |pair: &(char, char)| pair.0 == pair.1;
    let head: usize = before
        .chars()
        .zip(after.chars())
        .take_while(same)
        .map(|(character, _)| character.len_utf8())
        .sum();
    let (before, after) = (&before[head..], &after[head..]);
    let tail: usize = before
        .chars()
        .rev()
        .zip(after.chars().rev())
        .take_while(same)
        .map(|(character, _)| character.len_utf8())
        .sum();
    let start = start + head;
    let range = start..start + before.len() - tail;
    Some((range, after[..after.len() - tail].to_owned()))
}

impl Default for Sheet {
    fn default() -> Self {
        Self {
            pieces: Arc::new([]),
            base: Arc::new(Drawing::default()),
        }
    }
}

impl Sheet {
    pub fn parse(content: &str) -> Result<Self, Error> {
        Self::parse_with(content, &Files::default())
    }

    /// Reads a later text of the same drawing, and shares the files that are still the same.
    pub fn parse_again(&self, content: &str) -> Result<Self, Error> {
        Self::parse_with(content, &self.base.files)
    }

    fn parse_with(content: &str, known: &Files) -> Result<Self, Error> {
        let mut base = Drawing::parse_again(content, known)?;
        base.elements.clear();
        let elements = raw_scene(content)?.elements.map(RawValue::get);
        let elements: Option<Vec<&RawValue>> = serde_json::from_str(elements.unwrap_or("[]"))?;
        let elements = elements.unwrap_or_default();
        let pieces = elements.iter().map(|element| Piece::new(element.get()));
        Ok(Self {
            pieces: pieces.collect(),
            base: Arc::new(base),
        })
    }

    /// The edits that write this sheet into the text that it was read from, or into a later text of
    /// the same drawing.
    pub fn edits(&self, content: &str, updated_at: &str) -> Result<Vec<Edit>, Error> {
        let pieces: Vec<_> = self.pieces.iter().map(|piece| &*piece.source).collect();
        let written = format!("[{}]", pieces.join(","));
        let envelope: RawEnvelope = serde_json::from_str(content)?;
        let scene = raw_scene(content)?;
        let files = self.written_files(&scene)?;
        let mut edits = Vec::new();
        let mut missing = Vec::new();
        for (name, before, after) in [
            ("elements", scene.elements, Some(written)),
            ("files", scene.files, files),
        ] {
            let Some(after) = after else {
                continue;
            };
            match before {
                Some(before) => {
                    let start = range_in(content, before.get()).start;
                    edits.extend(smallest(before.get(), &after, start));
                }
                None => missing.push(format!(r#""{name}":{after}"#)),
            }
        }
        if !missing.is_empty() {
            let start = range_in(content, envelope.scene.get()).start + 1;
            let is_empty = content[start..].trim_start().starts_with('}');
            let comma = if is_empty { "" } else { "," };
            edits.push((start..start, missing.join(",") + comma));
        }
        let title = envelope.title.map(RawValue::get);
        let title = serde_json::from_str(title.unwrap_or("null"))?;
        if title_of(&title) != self.title() {
            let new = json!(self.title()).to_string();
            edits.push(match envelope.title {
                Some(before) => (range_in(content, before.get()), new),
                None => {
                    let start = content.find('{').map_or(0, |start| start + 1);
                    (start..start, format!(r#""title":{new},"#))
                }
            });
        }
        if let Some(before) = envelope.updated_at.filter(|_| !edits.is_empty()) {
            edits.push((
                range_in(content, before.get()),
                json!(updated_at).to_string(),
            ));
        }
        edits.sort_by_key(|(range, _)| range.start);
        Ok(edits)
    }

    /// The files with those that came with new images, and without those whose last image goes. The
    /// others stay, also when nothing shows them. `None` when nothing changes.
    fn written_files(&self, scene: &RawScene) -> Result<Option<String>, Error> {
        let before = scene.files.map(RawValue::get);
        let before = before.and_then(|files| serde_json::from_str::<Members>(files).ok());
        let mut files = before.map_or_else(Vec::new, |before| before.0);
        let used = used_files(self.pieces.iter());
        let is_there = |id: &str| files.iter().any(|(it, _)| it == id);
        let mut new: Vec<_> = self.base.files.iter().collect();
        new.retain(|(id, _)| used.contains(*id) && !is_there(id));
        new.sort_by_key(|(id, _)| *id);
        let count = files.len();
        if used.len() < count + new.len() {
            let elements = scene.elements.map_or("[]", RawValue::get);
            let elements: Option<Vec<&RawValue>> = serde_json::from_str(elements)?;
            let elements = elements.unwrap_or_default();
            let elements: Vec<_> = elements.iter().map(|it| Piece::new(it.get())).collect();
            let had = used_files(&elements);
            files.retain(|(id, _)| used.contains(id) || !had.contains(id));
        }
        if new.is_empty() && files.len() == count {
            return Ok(None);
        }
        let files = files.iter().map(|(id, file)| (id, file.get()));
        let files = files.chain(new.iter().map(|(id, file)| (*id, &*file.source)));
        let files: Vec<_> = files
            .map(|(id, file)| format!("{}:{file}", json!(id)))
            .collect();
        Ok(Some(format!("{{{}}}", files.join(","))))
    }

    /// Brings the changes that lead from `before` to `self` into a sheet that changed elsewhere.
    pub fn onto(&self, before: &Self, other: &Self) -> Self {
        let sources = |sheet: &Self| -> HashMap<String, Arc<str>> {
            let pieces = sheet.pieces.iter();
            pieces
                .filter_map(|piece| Some((piece.id()?.to_owned(), piece.source.clone())))
                .collect()
        };
        let (old, mine) = (sources(before), sources(self));
        let mut changed: HashMap<&str, &Piece> = self
            .pieces
            .iter()
            .filter_map(|piece| Some((piece.id()?, piece)))
            .filter(|(id, piece)| old.get(*id) != Some(&piece.source))
            .collect();
        let mut pieces = Vec::new();
        for piece in other.pieces.iter() {
            let Some(id) = piece.id() else {
                pieces.push(piece.clone());
                continue;
            };
            if old.contains_key(id) && !mine.contains_key(id) {
                continue;
            }
            pieces.push(changed.remove(id).unwrap_or(piece).clone());
        }
        let new = self.pieces.iter();
        let new = new.filter(|piece| piece.id().is_some_and(|id| changed.contains_key(id)));
        pieces.extend(new.cloned());
        // Another order is a change too, but only of the elements that both know.
        let order = |sheet: &Self| -> Vec<String> {
            let ids = sheet.pieces.iter().filter_map(Piece::id);
            ids.filter(|id| old.contains_key(*id) && mine.contains_key(*id))
                .map(str::to_owned)
                .collect()
        };
        let wanted = order(self);
        if wanted != order(before) {
            let mut found: HashMap<String, Piece> = pieces
                .iter()
                .filter_map(|piece| Some((piece.id()?.to_owned(), piece.clone())))
                .filter(|(id, _)| old.contains_key(id) && mine.contains_key(id))
                .collect();
            let is_known: Vec<_> = pieces
                .iter()
                .map(|piece| piece.id().is_some_and(|id| found.contains_key(id)))
                .collect();
            let sorted: Vec<_> = wanted.iter().filter_map(|id| found.remove(id)).collect();
            let places = pieces.iter_mut().zip(is_known).filter(|(_, known)| *known);
            for ((piece, _), sorted) in places.zip(sorted) {
                *piece = sorted;
            }
        }
        let sheet = Self {
            pieces: pieces.into(),
            base: other.base.clone(),
        };
        let sheet = if self.title() == before.title() {
            sheet
        } else {
            sheet.with_title(self.title())
        };
        let files = self.base.files.iter();
        let files = files.filter(|(id, _)| !other.has_file(id));
        sheet.with_files(files.map(|(id, file)| (id.clone(), file.clone())))
    }

    pub(crate) fn elements(&self) -> impl DoubleEndedIterator<Item = &Arc<Element>> {
        self.pieces
            .iter()
            .filter_map(|piece| piece.element.as_ref())
    }

    pub(crate) fn element(&self, id: &str) -> Option<&Arc<Element>> {
        self.elements().find(|element| element.id == id)
    }

    /// The part of the drawing inside of an area. `background` says whether it covers what is
    /// behind it.
    pub fn picture(&self, area: [f64; 4], background: bool, shows: impl Fn(&str) -> bool) -> Svg {
        let drawing = Drawing {
            elements: self.elements().cloned().collect(),
            ..(*self.base).clone()
        };
        drawing.paint(area, background, Cropped::Whole, |element| {
            shows(&element.id)
        })
    }

    pub fn title(&self) -> &str {
        &self.base.title
    }

    /// Without letters it gets the name of a new drawing.
    pub fn with_title(&self, title: &str) -> Self {
        let base = Drawing {
            title: title_of(&json!(title)).to_owned(),
            ..(*self.base).clone()
        };
        Self {
            pieces: self.pieces.clone(),
            base: Arc::new(base),
        }
    }

    /// The color behind everything, as CSS writes it.
    pub fn background(&self) -> &str {
        self.base.background.as_deref().unwrap_or(CANVAS)
    }

    /// The box around everything, or around some elements.
    pub fn bounds(&self, of: Option<&HashSet<String>>) -> Option<[f64; 4]> {
        let elements = self.elements();
        let elements = elements.filter(|element| of.is_none_or(|of| of.contains(&element.id)));
        around(elements.flat_map(|element| element.turned_corners()))
    }

    pub fn is_same(&self, other: &Self) -> bool {
        self.title() == other.title()
            && self.pieces.len() == other.pieces.len()
            && (self.pieces.iter().zip(other.pieces.iter()))
                .all(|(a, b)| is_same_json(&a.source, &b.source))
    }

    pub fn contains(&self, id: &str) -> bool {
        self.element(id).is_some()
    }

    pub fn ids(&self) -> impl Iterator<Item = &str> {
        self.elements()
            .filter(|element| !element.locked && !element.id.is_empty())
            .map(|element| element.id.as_str())
    }

    pub fn without(&self, ids: &HashSet<String>) -> Self {
        let pieces = self.pieces.iter();
        let kept = pieces.filter(|piece| piece.id().is_none_or(|id| !ids.contains(id)));
        self.with_pieces(kept.cloned().collect())
    }

    pub(crate) fn file(&self, id: &str) -> Option<&File> {
        self.base.files.get(id)
    }

    /// Puts what another sheet has in the place of an element right behind that element.
    pub(crate) fn with_piece_before(&self, id: &str, other: &Self) -> Self {
        let mut pieces = Vec::with_capacity(self.pieces.len() + 1);
        for (piece, new) in self.pieces.iter().zip(other.pieces.iter()) {
            if piece.id() == Some(id) {
                pieces.push(new.clone());
            }
            pieces.push(piece.clone());
        }
        self.with_pieces(pieces)
    }

    pub(crate) fn with(&self, fields: &Map<String, Value>) -> Self {
        self.with_all(std::slice::from_ref(fields))
    }

    pub(crate) fn with_all(&self, elements: &[Map<String, Value>]) -> Self {
        let new = elements.iter();
        let new = new.map(|fields| Piece::new(&json!(fields).to_string()));
        let pieces = self.pieces.iter().cloned().chain(new);
        self.with_pieces(pieces.collect())
    }

    /// Changes the fields of some elements. The JSON has numbers that count the changes, by which
    /// Excalidraw chooses the later one of two.
    pub(crate) fn map(
        &self,
        ids: &HashSet<String>,
        change: impl Fn(&Element, &mut Map<String, Value>),
    ) -> Self {
        let pieces = self.pieces.iter().map(|piece| {
            let element = piece.element.as_ref();
            let Some(element) = element.filter(|element| ids.contains(&element.id)) else {
                return piece.clone();
            };
            let Ok(before) = serde_json::from_str::<Map<String, Value>>(&piece.source) else {
                return piece.clone();
            };
            let mut fields = before.clone();
            change(element, &mut fields);
            if fields == before {
                return piece.clone();
            }
            let version = fields.get("version").and_then(Value::as_u64).unwrap_or(0);
            fields.insert("version".into(), json!(version.wrapping_add(1)));
            let nonce = fields.get("versionNonce").and_then(Value::as_u64);
            let nonce = nonce.unwrap_or(0).wrapping_mul(1_103_515_245);
            let nonce = nonce.wrapping_add(version).wrapping_add(12_345) % (1 << 31);
            fields.insert("versionNonce".into(), json!(nonce));
            Piece::new(&json!(fields).to_string())
        });
        self.with_pieces(pieces.collect())
    }

    /// The elements that are new, gone or different.
    pub fn changed_from(&self, before: &Self) -> HashSet<String> {
        let (old, new) = (before.by_id(), self.by_id());
        let is_same = |a: &Arc<str>, b: &Arc<str>| Arc::ptr_eq(a, b) || a == b;
        let changed = new
            .iter()
            .filter(|(id, new)| !old.get(*id).is_some_and(|old| is_same(old, new)));
        let gone = old.iter().filter(|(id, _)| !new.contains_key(*id));
        changed
            .chain(gone)
            .map(|(id, _)| (*id).to_owned())
            .collect()
    }

    fn by_id(&self) -> HashMap<&str, &Arc<str>> {
        let pieces = self.pieces.iter();
        pieces
            .filter_map(|piece| Some((piece.id()?, &piece.source)))
            .collect()
    }

    pub(crate) fn has_file(&self, id: &str) -> bool {
        self.base.files.contains_key(id)
    }

    pub(crate) fn has_same_file(&self, id: &str, other: &File) -> bool {
        let file = self.base.files.get(id);
        file.is_some_and(|file| file.is_same(other))
    }

    pub(crate) fn with_files(&self, files: impl IntoIterator<Item = (String, File)>) -> Self {
        let mut new = files.into_iter().peekable();
        if new.peek().is_none() {
            return self.clone();
        }
        let mut base = (*self.base).clone();
        Arc::make_mut(&mut base.files).extend(new);
        Self {
            pieces: self.pieces.clone(),
            base: Arc::new(base),
        }
    }

    /// The files that some elements show.
    pub(crate) fn files_of(&self, ids: &HashSet<String>) -> impl Iterator<Item = (&String, &File)> {
        let pieces = self.pieces.iter();
        let shown = pieces.filter(|piece| piece.id().is_some_and(|id| ids.contains(id)));
        let shown = used_files(shown);
        let files = self.base.files.iter();
        files.filter(move |(id, _)| shown.contains(*id))
    }

    pub(crate) fn sources(&self, ids: &HashSet<String>) -> impl Iterator<Item = &str> {
        let pieces = self.pieces.iter();
        let chosen = pieces.filter(|piece| piece.id().is_some_and(|id| ids.contains(id)));
        chosen.map(|piece| &*piece.source)
    }

    /// Moves elements among the others. `place` gets the elements that stay and whether each of
    /// all of them moves, from back to front, and says how many stay behind them.
    pub(crate) fn placed(
        &self,
        ids: &HashSet<String>,
        place: impl FnOnce(&[Option<&str>], &[bool]) -> usize,
    ) -> Self {
        let is_moving = |piece: &Piece| piece.id().is_some_and(|id| ids.contains(id));
        let all: Vec<bool> = self.pieces.iter().map(is_moving).collect();
        let (moving, mut staying): (Vec<_>, Vec<_>) =
            self.pieces.iter().cloned().partition(is_moving);
        let names: Vec<_> = staying.iter().map(Piece::id).collect();
        let at = place(&names, &all).min(staying.len());
        staying.splice(at..at, moving);
        self.with_pieces(staying)
    }

    fn with_pieces(&self, pieces: Vec<Piece>) -> Self {
        Self {
            pieces: pieces.into(),
            base: self.base.clone(),
        }
    }

    /// The text inside of a shape, by the id of the shape.
    pub(crate) fn text_inside(&self, id: &str) -> impl Iterator<Item = &Arc<Element>> {
        self.elements().filter(move |element| match &element.shape {
            Shape::Text(text) => text.container_id.as_deref() == Some(id),
            _ => false,
        })
    }
}

/// A line break between the parts of an element becomes a space in the note.
fn is_same_json(a: &str, b: &str) -> bool {
    let plain = |byte: u8| {
        if matches!(byte, b'\n' | b'\r') {
            b' '
        } else {
            byte
        }
    };
    a == b || (a.len() == b.len() && a.bytes().map(plain).eq(b.bytes().map(plain)))
}

fn used_files<'a>(pieces: impl IntoIterator<Item = &'a Piece>) -> HashSet<String> {
    pieces.into_iter().filter_map(Piece::file).collect()
}

fn raw_scene(content: &str) -> Result<RawScene<'_>, Error> {
    let envelope: RawEnvelope = serde_json::from_str(content)?;
    Ok(serde_json::from_str(envelope.scene.get())?)
}

pub(crate) fn around(points: impl IntoIterator<Item = (f64, f64)>) -> Option<[f64; 4]> {
    points.into_iter().fold(None, |around, (x, y)| {
        let [left, top, right, bottom] = around.unwrap_or([x, y, x, y]);
        Some([left.min(x), top.min(y), right.max(x), bottom.max(y)])
    })
}
