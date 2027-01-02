use gpui_shared_string::SharedString;

use crate::{Language, Text};

/// What a command, a page or a kind of tab is called, for whoever keeps it. A name of the app follows
/// a change of the language, and one that a plugin gave stays as it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Name {
    Text(Text),
    Given(SharedString),
}

impl Name {
    /// The name in the language in use now.
    pub fn text(&self) -> SharedString {
        match self {
            Self::Text(text) => (*text).into(),
            Self::Given(name) => name.clone(),
        }
    }

    /// Names are compared in English.
    pub fn in_language(&self, language: Language) -> &str {
        match self {
            Self::Text(text) => text.in_language(language),
            Self::Given(name) => name,
        }
    }
}

impl Default for Name {
    fn default() -> Self {
        Self::Given(SharedString::default())
    }
}

impl From<Text> for Name {
    fn from(text: Text) -> Self {
        Self::Text(text)
    }
}

impl From<SharedString> for Name {
    fn from(name: SharedString) -> Self {
        Self::Given(name)
    }
}

impl From<String> for Name {
    fn from(name: String) -> Self {
        Self::Given(name.into())
    }
}

impl From<&'static str> for Name {
    fn from(name: &'static str) -> Self {
        Self::Given(name.into())
    }
}
