use std::{
    fmt::{self, Debug, Display, Formatter},
    sync::Arc,
};

use crate::{Language, current};

/// A text without values, in every language. It is as small as a reference, and whoever keeps one
/// follows a change of the language.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Text(&'static [&'static str; Language::ALL.len()]);

impl Text {
    /// For [`tr!`](crate::tr), which has the languages in the order of [`Language::ALL`].
    #[doc(hidden)]
    pub const fn new(languages: &'static [&'static str; Language::ALL.len()]) -> Self {
        Self(languages)
    }

    /// The text in the language in use now.
    pub fn as_str(self) -> &'static str {
        self.in_language(current())
    }

    /// Search also finds commands and settings by their English name, which guides use.
    pub fn in_language(self, language: Language) -> &'static str {
        self.0[language as usize]
    }
}

impl Display for Text {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        formatter.pad(self.as_str())
    }
}

impl Debug for Text {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        Debug::fmt(self.in_language(Language::English), formatter)
    }
}

impl AsRef<str> for Text {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl From<Text> for &'static str {
    fn from(text: Text) -> Self {
        text.as_str()
    }
}

impl From<Text> for String {
    fn from(text: Text) -> Self {
        text.as_str().to_owned()
    }
}

impl From<Text> for Arc<str> {
    fn from(text: Text) -> Self {
        text.as_str().into()
    }
}

#[cfg(feature = "gpui")]
impl From<Text> for gpui_shared_string::SharedString {
    fn from(text: Text) -> Self {
        Self::new_static(text.as_str())
    }
}
