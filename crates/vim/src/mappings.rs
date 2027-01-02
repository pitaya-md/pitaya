//! Keys that stand for other keys. They last until the app closes.

use gpui::{App, Context, Window};
use language::tr;
use std::{rc::Rc, time::Duration};

use crate::{
    Vim,
    command::Key,
    registers::{Shared, shared},
};

/// How fast keys have to follow each other while typing, to be a mapping and not text.
const TYPING_TIMEOUT: Duration = Duration::from_millis(200);

/// Where a mapping works.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Place {
    Normal,
    Visual,
    /// After an operator, such as `d`.
    Operator,
    Insert,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Mapping {
    keys: Vec<Key>,
    to: Vec<Key>,
    places: Vec<Place>,
    /// Whether what it stands for is never a mapping itself.
    is_plain: bool,
}

/// What a line such as `:nmap` does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MapCommand {
    Map {
        place: Option<Place>,
        is_plain: bool,
    },
    Unmap,
    Clear(Option<Place>),
}

enum Found {
    Whole(Rc<Mapping>),
    /// More keys have to come.
    Start,
    Nothing,
}

impl MapCommand {
    pub const ALL: [(&str, &str, Self); 16] = [
        ("map", "map", Self::map(None, false)),
        ("nm", "nmap", Self::map(Some(Place::Normal), false)),
        ("vm", "vmap", Self::map(Some(Place::Visual), false)),
        ("om", "omap", Self::map(Some(Place::Operator), false)),
        ("im", "imap", Self::map(Some(Place::Insert), false)),
        ("no", "noremap", Self::map(None, true)),
        ("nn", "nnoremap", Self::map(Some(Place::Normal), true)),
        ("vn", "vnoremap", Self::map(Some(Place::Visual), true)),
        ("ono", "onoremap", Self::map(Some(Place::Operator), true)),
        ("ino", "inoremap", Self::map(Some(Place::Insert), true)),
        ("unmap", "unmap", Self::Unmap),
        ("mapc", "mapclear", Self::Clear(None)),
        ("nmapc", "nmapclear", Self::Clear(Some(Place::Normal))),
        ("vmapc", "vmapclear", Self::Clear(Some(Place::Visual))),
        ("omapc", "omapclear", Self::Clear(Some(Place::Operator))),
        ("imapc", "imapclear", Self::Clear(Some(Place::Insert))),
    ];

    const fn map(place: Option<Place>, is_plain: bool) -> Self {
        Self::Map { place, is_plain }
    }
}

impl Shared {
    fn unmap(&mut self, keys: &[Key], places: &[Place]) {
        self.change_mappings(places, |mapping| mapping.keys == keys);
    }

    /// Takes places away from the mappings that `is_meant` chooses.
    fn change_mappings(&mut self, places: &[Place], is_meant: impl Fn(&Mapping) -> bool) {
        let kept = self.mappings.drain(..).filter_map(|mapping| {
            if !is_meant(&mapping) {
                return Some(mapping);
            }
            let mut left = mapping.places.clone();
            left.retain(|place| !places.contains(place));
            (!left.is_empty()).then(|| {
                Rc::new(Mapping {
                    keys: mapping.keys.clone(),
                    to: mapping.to.clone(),
                    places: left,
                    is_plain: mapping.is_plain,
                })
            })
        });
        self.mappings = kept.collect();
    }
}

const ALL_PLACES: [Place; 4] = [Place::Normal, Place::Visual, Place::Operator, Place::Insert];

impl Vim {
    pub(crate) fn change_mappings(
        &mut self,
        command: MapCommand,
        typed: &str,
        cx: &mut Context<Self>,
    ) {
        let typed = typed.trim_start();
        let (from, to) = typed
            .split_once(char::is_whitespace)
            .map_or((typed, ""), |(from, to)| (from, to.trim()));
        let shared = shared(cx);
        // A name after `:` stands for keys or for another line.
        let name = from.strip_prefix(':').filter(|name| !name.is_empty());
        match (command, name) {
            (MapCommand::Clear(place), _) => {
                let places = place.map_or(ALL_PLACES.to_vec(), |place| vec![place]);
                shared.change_mappings(&places, |_| true);
            }
            (MapCommand::Unmap, Some(name)) => {
                if shared.lines.remove(name).is_none() {
                    self.show_message(tr!("No such mapping: {from}"), cx);
                }
            }
            (MapCommand::Unmap, None) => {
                let keys = parse_keys(from);
                let before = shared.mappings.clone();
                shared.unmap(&keys, &ALL_PLACES);
                if shared.mappings == before {
                    self.show_message(tr!("No such mapping: {from}"), cx);
                }
            }
            (MapCommand::Map { .. }, _) if from.is_empty() || to.is_empty() => {
                self.show_message(tr!("Type the keys and what they stand for"), cx);
            }
            (MapCommand::Map { .. }, Some(name)) => {
                shared.lines.insert(name.to_owned(), to.to_owned());
            }
            (MapCommand::Map { place, is_plain }, None) => {
                let places = place.map_or(ALL_PLACES[..3].to_vec(), |place| vec![place]);
                let keys = parse_keys(from);
                shared.unmap(&keys, &places);
                shared.mappings.push(Rc::new(Mapping {
                    keys,
                    to: parse_keys(to),
                    places,
                    is_plain,
                }));
            }
        }
    }

    fn mapping(&self, keys: &[Key], place: Place, cx: &App) -> Found {
        let Some(shared) = cx.try_global::<Shared>().filter(|_| !self.is_plain) else {
            return Found::Nothing;
        };
        let mut fitting = shared.mappings.iter().filter(|mapping| {
            mapping.places.contains(&place)
                && mapping.keys.starts_with(keys)
                && !self.running.contains(mapping)
        });
        let Some(first) = fitting.next() else {
            return Found::Nothing;
        };
        let mut all = std::iter::once(first).chain(fitting);
        let whole = all.find(|mapping| mapping.keys.len() == keys.len());
        whole.map_or(Found::Start, |mapping| Found::Whole(mapping.clone()))
    }

    /// Whether a mapping starts with what is pressed and one more key.
    pub(crate) fn is_mapped(&self, key: Key, cx: &App) -> bool {
        let Some(place) = self.place() else {
            return false;
        };
        let mut keys = self.held.clone();
        keys.push(key);
        !matches!(self.mapping(&keys, place, cx), Found::Nothing)
    }

    /// Which mappings the next key can start. Keys that a command asks for, such as the one after
    /// `f`, are never one.
    fn place(&self) -> Option<Place> {
        let mut keys = self.keys.as_slice();
        let mut has_count = false;
        loop {
            keys = match keys {
                [Key::Char('"'), _, rest @ ..] => rest,
                [Key::Char(digit), rest @ ..]
                    if digit.is_ascii_digit() && (*digit != '0' || has_count) =>
                {
                    has_count = true;
                    rest
                }
                _ => break,
            };
        }
        let is_operator = match keys {
            [] => {
                return Some(if self.is_visual() {
                    Place::Visual
                } else {
                    Place::Normal
                });
            }
            [Key::Char('d' | 'c' | 'y' | '>' | '<'), rest @ ..]
            | [Key::Char('g'), Key::Char('~' | 'u' | 'U'), rest @ ..] => {
                let is_digit = |key: &Key| matches!(key, Key::Char('0'..='9'));
                !self.is_visual() && rest.iter().all(is_digit)
            }
            _ => false,
        };
        is_operator.then_some(Place::Operator)
    }

    /// Takes a key that can be, or be part of, a mapping.
    pub(crate) fn press_mapped(&mut self, key: Key, window: &mut Window, cx: &mut Context<Self>) {
        let goes_on =
            matches!(key, Key::Char('0')) && matches!(self.keys.last(), Some(Key::Char('0'..='9')));
        let place = self.place().filter(|_| !goes_on);
        let Some(place) = place else {
            return self.press_own(key, window, cx);
        };
        self.held.push(key);
        match self.mapping(&self.held, place, cx) {
            Found::Start => {}
            Found::Whole(mapping) => {
                self.held.clear();
                self.run_mapping(mapping, window, cx);
            }
            Found::Nothing => {
                let mut held = std::mem::take(&mut self.held).into_iter();
                if let Some(first) = held.next() {
                    self.press_own(first, window, cx);
                }
                for key in held {
                    self.press_mapped(key, window, cx);
                }
            }
        }
    }

    fn run_mapping(&mut self, mapping: Rc<Mapping>, window: &mut Window, cx: &mut Context<Self>) {
        let is_plain = std::mem::replace(&mut self.is_plain, mapping.is_plain);
        self.running.push(mapping.clone());
        self.feed(&mapping.to, window, cx);
        self.running.pop();
        self.is_plain = is_plain;
    }

    /// Whether a key that is typed into the text ended a mapping. The keys before it are in the
    /// text already, so they go away.
    pub(crate) fn press_mapping_in_text(
        &mut self,
        key: Key,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let now = cx.background_executor().now();
        if self
            .typed_at
            .is_some_and(|at| now.duration_since(at) > TYPING_TIMEOUT)
        {
            self.held.clear();
        }
        self.typed_at = Some(now);
        self.held.push(key);
        let mapping = loop {
            if self.held.is_empty() {
                return false;
            }
            match self.mapping(&self.held, Place::Insert, cx) {
                Found::Whole(mapping) => break mapping,
                Found::Start => return false,
                Found::Nothing => _ = self.held.remove(0),
            }
        };
        let mut typed = std::mem::take(&mut self.held);
        typed.pop();
        let typed: String = typed
            .iter()
            .filter_map(|key| match key {
                Key::Char(character) => Some(*character),
                _ => None,
            })
            .collect();
        let snapshot = self.snapshot(cx);
        let ranges = self.carets(cx).into_iter().map(|caret| {
            let start = caret.checked_sub(typed.len())?;
            (snapshot.is_char_boundary(start) && snapshot.slice(start..caret) == typed)
                .then_some(start..caret)
        });
        let Some(ranges) = ranges.collect::<Option<Vec<_>>>() else {
            return false;
        };
        if !typed.is_empty() {
            let edits = ranges.into_iter().map(|range| (range, "".into()));
            self.edit(edits.collect(), crate::ends_of_edits, cx);
        }
        self.run_mapping(mapping, window, cx);
        true
    }
}

/// Reads keys as people write them: `dw`, `<Esc>`, `<C-d>`.
pub(crate) fn parse_keys(text: &str) -> Vec<Key> {
    let mut keys = Vec::new();
    let mut rest = text;
    while let Some(first) = rest.chars().next() {
        let named = rest.strip_prefix('<').and_then(|rest| rest.split_once('>'));
        if let Some((name, after)) = named
            && let Some(key) = key_named(name)
        {
            keys.extend(key);
            rest = after;
            continue;
        }
        match first {
            '\n' => keys.push(Key::Enter),
            '\t' => keys.push(Key::Tab),
            '\r' => {}
            first => keys.push(Key::Char(first)),
        }
        rest = &rest[first.len_utf8()..];
    }
    keys
}

/// The key with a name. `<Nop>` is a name for no key.
fn key_named(name: &str) -> Option<Option<Key>> {
    let name = name.to_lowercase();
    Some(Some(match name.as_str() {
        "nop" => return Some(None),
        "cr" | "enter" | "return" => Key::Enter,
        "esc" | "c-[" | "c-c" => Key::Escape,
        "bs" => Key::Backspace,
        "del" => Key::Delete,
        "tab" => Key::Tab,
        "space" => Key::Char(' '),
        "lt" => Key::Char('<'),
        "bar" => Key::Char('|'),
        "left" => Key::Left,
        "right" => Key::Right,
        "up" => Key::Up,
        "down" => Key::Down,
        "home" => Key::Home,
        "end" => Key::End,
        "pageup" => Key::PageUp,
        "pagedown" => Key::PageDown,
        _ => {
            let mut characters = name.strip_prefix("c-")?.chars();
            let character = characters.next()?;
            characters
                .next()
                .is_none()
                .then_some(Key::Ctrl(character))?
        }
    }))
}

/// Writes a key as [`parse_keys`] reads it.
pub(crate) fn write_key(key: Key) -> String {
    let name = match key {
        Key::Char('<') => "lt",
        Key::Char(character) => return character.to_string(),
        Key::Ctrl(character) => return format!("<C-{character}>"),
        Key::Enter => "CR",
        Key::Escape => "Esc",
        Key::Backspace => "BS",
        Key::Delete => "Del",
        Key::Tab => "Tab",
        Key::Left => "Left",
        Key::Right => "Right",
        Key::Up => "Up",
        Key::Down => "Down",
        Key::Home => "Home",
        Key::End => "End",
        Key::PageUp => "PageUp",
        Key::PageDown => "PageDown",
    };
    format!("<{name}>")
}
