use std::{fmt, sync::Arc};

/// Keys that are pressed together, written as `mod+shift+f`.
///
/// `mod` is Command on a Mac and Control elsewhere. The key has the name that browsers give it, in
/// lower case, and it is the character that the keys type together with Shift.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Shortcut {
    pub main: bool,
    pub control: bool,
    /// Command on a Mac and the Windows key elsewhere.
    pub meta: bool,
    pub shift: bool,
    pub alt: bool,
    key: Arc<str>,
}

impl Shortcut {
    /// A key without modifiers. `None` when it has no name.
    pub fn new(key: &str) -> Option<Self> {
        let key = key.to_lowercase();
        let has_name = !key.is_empty() && !key.contains(char::is_whitespace);
        has_name.then(|| Self {
            key: key.into(),
            ..Self::default()
        })
    }

    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let (modifiers, plus) = match text.strip_suffix('+') {
            Some("") => ("", true),
            Some(rest) if rest.ends_with('+') => (&rest[..rest.len() - 1], true),
            _ => (text, false),
        };
        let parts = modifiers.split('+').map(str::trim);
        let mut shortcut = Self::default();
        let mut key = None;
        for part in parts {
            let modifier = match part.to_lowercase().as_str() {
                "mod" => &mut shortcut.main,
                "ctrl" => &mut shortcut.control,
                "meta" => &mut shortcut.meta,
                "shift" => &mut shortcut.shift,
                "alt" => &mut shortcut.alt,
                "" if text == "+" => continue,
                _ => {
                    key.get_or_insert(part);
                    continue;
                }
            };
            *modifier = true;
        }
        let key = key.or_else(|| plus.then_some("+"))?;
        Some(Self {
            key: Self::new(key)?.key,
            ..shortcut
        })
    }

    pub fn key(&self) -> &str {
        &self.key
    }

    /// Whether the keys type text, so that a shortcut on them would take a letter from the user.
    pub fn types_text(&self) -> bool {
        let is_character = self.key.chars().count() == 1 || &*self.key == "space";
        is_character && !(self.main || self.control || self.meta || self.alt)
    }
}

impl fmt::Display for Shortcut {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let modifiers = [
            (self.main, "mod"),
            (self.control, "ctrl"),
            (self.meta, "meta"),
            (self.shift, "shift"),
            (self.alt, "alt"),
        ];
        for (is_held, name) in modifiers {
            if is_held {
                write!(formatter, "{name}+")?;
            }
        }
        formatter.write_str(&self.key)
    }
}
