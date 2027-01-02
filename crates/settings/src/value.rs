use std::sync::Arc;

use language::{Text, tr};
use markdown::ClockTime;
use serde_json::{Map, Value};

/// A value that a settings file can hold.
pub trait Stored: Sized {
    /// `None` for a value that the setting cannot have.
    fn read(value: &Value) -> Option<Self>;
    fn write(&self) -> Value;
}

impl Stored for bool {
    fn read(value: &Value) -> Option<Self> {
        value.as_bool()
    }

    fn write(&self) -> Value {
        Value::Bool(*self)
    }
}

impl Stored for Arc<str> {
    fn read(value: &Value) -> Option<Self> {
        value.as_str().map(Self::from)
    }

    fn write(&self) -> Value {
        Value::from(&**self)
    }
}

impl Stored for Map<String, Value> {
    fn read(value: &Value) -> Option<Self> {
        value.as_object().cloned()
    }

    fn write(&self) -> Value {
        Value::Object(self.clone())
    }
}

impl Stored for Vec<Arc<str>> {
    fn read(value: &Value) -> Option<Self> {
        value.as_array()?.iter().map(Stored::read).collect()
    }

    fn write(&self) -> Value {
        self.iter().map(Stored::write).collect()
    }
}

/// `HH:MM`.
impl Stored for ClockTime {
    fn read(value: &Value) -> Option<Self> {
        let [hour_tens, hour, b':', minute_tens, minute] = *value.as_str()?.as_bytes() else {
            return None;
        };
        let number = |tens: u8, ones: u8| {
            let is_number = tens.is_ascii_digit() && ones.is_ascii_digit();
            is_number.then(|| (tens - b'0') * 10 + ones - b'0')
        };
        Self::new(number(hour_tens, hour)?, number(minute_tens, minute)?)
    }

    fn write(&self) -> Value {
        Value::from(self.to_string())
    }
}

/// A number from `MIN` to `MAX`, both included.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub struct Number<const MIN: i64, const MAX: i64>(f64);

pub type FontSize = Number<10, 24>;
/// A multiple of the font size.
pub type LineHeight = Number<1, 2>;
pub type TabSize = Number<2, 8>;
/// Milliseconds.
pub type SaveInterval = Number<1000, { i64::MAX }>;

impl<const MIN: i64, const MAX: i64> Number<MIN, MAX> {
    pub const MIN: f64 = MIN as f64;
    pub const MAX: f64 = MAX as f64;

    pub fn new(number: f64) -> Option<Self> {
        (Self::MIN..=Self::MAX)
            .contains(&number)
            .then_some(Self(number))
    }

    /// The number, or the limit that is nearest to it. `NaN` becomes the lower limit.
    pub fn clamped(number: f64) -> Self {
        Self(number.max(Self::MIN).min(Self::MAX))
    }

    pub fn get(self) -> f64 {
        self.0
    }
}

impl<const MIN: i64, const MAX: i64> Stored for Number<MIN, MAX> {
    fn read(value: &Value) -> Option<Self> {
        Self::new(value.as_f64()?)
    }

    /// Without a fraction when there is none, as JavaScript writes numbers.
    fn write(&self) -> Value {
        const LARGEST_EXACT: f64 = 9_007_199_254_740_991.0;
        if self.0.fract() == 0.0 && self.0.abs() <= LARGEST_EXACT {
            Value::from(self.0 as i64)
        } else {
            Value::from(self.0)
        }
    }
}

/// A font that the user chose, or the one of the theme.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FontFamily(Option<Arc<str>>);

impl FontFamily {
    const SYSTEM: &str = "System Default";

    pub fn named(name: &str) -> Self {
        Self((name != Self::SYSTEM).then(|| name.into()))
    }

    /// `None` leaves the choice to the theme.
    pub fn name(&self) -> Option<&Arc<str>> {
        self.0.as_ref()
    }

    pub fn label(&self) -> &str {
        self.0
            .as_deref()
            .unwrap_or_else(|| tr!("System Default").as_str())
    }
}

impl Stored for FontFamily {
    fn read(value: &Value) -> Option<Self> {
        value.as_str().map(Self::named)
    }

    fn write(&self) -> Value {
        Value::from(self.0.as_deref().unwrap_or(Self::SYSTEM))
    }
}

/// How a date is written in a file name, such as `yyyy-MM-dd`. It is never empty.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DatePattern(Arc<str>);

impl DatePattern {
    pub fn new(pattern: &str) -> Option<Self> {
        (!pattern.is_empty()).then(|| Self(pattern.into()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Default for DatePattern {
    fn default() -> Self {
        Self("yyyy-MM-dd".into())
    }
}

impl Stored for DatePattern {
    fn read(value: &Value) -> Option<Self> {
        Self::new(value.as_str()?)
    }

    fn write(&self) -> Value {
        Value::from(self.as_str())
    }
}

/// One of a few values that have names.
pub trait Choice: Copy + PartialEq + 'static {
    /// In the order that a menu shows them.
    const ALL: &'static [Self];

    /// The name in the file.
    fn id(self) -> &'static str;

    /// The name that the user sees.
    fn label(self) -> Text;
}

macro_rules! choices {
    ($($(#[$meta:meta])* $name:ident { $($(#[$variant_meta:meta])* $variant:ident $id:literal $label:expr,)* })*) => {$(
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
        pub enum $name {
            $($(#[$variant_meta])* $variant,)*
        }

        impl Choice for $name {
            const ALL: &'static [Self] = &[$(Self::$variant,)*];

            fn id(self) -> &'static str {
                match self {
                    $(Self::$variant => $id,)*
                }
            }

            fn label(self) -> Text {
                match self {
                    $(Self::$variant => $label,)*
                }
            }
        }

        impl Stored for $name {
            fn read(value: &Value) -> Option<Self> {
                let id = value.as_str()?;
                Self::ALL.iter().copied().find(|choice| choice.id() == id)
            }

            fn write(&self) -> Value {
                Value::from(self.id())
            }
        }
    )*};
}

choices! {
    /// The language of the app.
    AppLanguage {
        /// That of the computer, or English when the app does not have it.
        #[default]
        System "system" tr!("System"),
        English "en" tr!("English"),
        Portuguese "pt-BR" tr!("Português (Brasil)"),
    }

    ColorScheme {
        Light "light" tr!("Light"),
        Dark "dark" tr!("Dark"),
        #[default]
        System "system" tr!("System"),
    }

    WorkspaceMode {
        #[default]
        Full "full" tr!("Full workspace"),
        /// Only the note, without anything around it.
        Writing "writing" tr!("Writing"),
    }

    /// How wide the text of a note gets.
    TextWidth {
        /// What the theme sets.
        #[default]
        Comfortable "comfortable" tr!("Comfortable"),
        Wide "wide" tr!("Wide"),
        Full "full" tr!("Whole window"),
    }

    /// Where images go that are pasted or dropped into a note.
    ImageStorage {
        #[default]
        NextToNote "same" tr!("Same folder as note"),
        VaultRoot "root" tr!("Vault root"),
        Folder "custom" tr!("Custom folder"),
    }

    UpdateChannel {
        #[default]
        Stable "stable" tr!("Stable"),
        Beta "beta" tr!("Beta"),
    }

    /// How long before a task with a time its reminder comes.
    DefaultReminder {
        #[default]
        AtTime "at" tr!("At time"),
        FiveMinutes "5" tr!("5 min"),
        FifteenMinutes "15" tr!("15 min"),
        OneHour "60" tr!("1 hour"),
    }
}
