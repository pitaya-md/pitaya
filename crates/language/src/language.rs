//! The language of the app. The English of a text is in the code, and [`tr!`] finds its translation
//! while the app compiles, so no file is read when the app starts.

extern crate self as language;

/// Says that this crate has translations. It goes in the root of the crate, which then compiles
/// again after a change of them. In tests, it checks them too.
#[macro_export]
macro_rules! translations {
    () => {
        const TRANSLATIONS_ARE_DECLARED: () = {
            include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/languages/pt-BR.json"));
        };

        #[cfg(test)]
        #[test]
        fn translations_are_in_order() {
            $crate::check_translations(env!("CARGO_MANIFEST_DIR"));
        }
    };
}

mod date;
#[cfg(feature = "gpui")]
mod name;
mod number;
#[cfg(feature = "test-support")]
mod test_support;
mod text;

use std::{
    cell::Cell,
    sync::atomic::{AtomicU8, Ordering},
};

pub use date::{
    day_of_month, long_date, long_date_with_year, month, short_date, short_date_with_year,
    short_month, short_weekday, weekday,
};
pub use language_macros::tr;
#[cfg(feature = "gpui")]
pub use name::Name;
pub use number::{decimal, number};
#[cfg(feature = "test-support")]
pub use test_support::check_translations;
pub use text::Text;

translations!();

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Language {
    #[default]
    English,
    /// The Portuguese of Brazil.
    Portuguese,
}

impl Language {
    pub const ALL: [Self; 2] = [Self::English, Self::Portuguese];

    /// The name in settings, and what plugins get.
    pub fn tag(self) -> &'static str {
        match self {
            Self::English => "en",
            Self::Portuguese => "pt-BR",
        }
    }

    /// The language for a tag such as `pt_BR.UTF-8` or `pt-PT`, if the app has it.
    pub fn from_tag(tag: &str) -> Option<Self> {
        let language = tag.split(['-', '_', '.']).next()?;
        let is_language = |name: &str| language.eq_ignore_ascii_case(name);
        match () {
            () if is_language("en") => Some(Self::English),
            () if is_language("pt") => Some(Self::Portuguese),
            () => None,
        }
    }
}

static CURRENT: AtomicU8 = AtomicU8::new(Language::English as u8);

thread_local! {
    static OF_THIS_WORK: Cell<Option<Language>> = const { Cell::new(None) };
}

/// Runs what writes texts that are not for the person, such as the log and the answers to agents.
/// Every text that this thread makes meanwhile is in English.
pub fn in_english<R>(work: impl FnOnce() -> R) -> R {
    within(Language::English, work)
}

/// What `work` gives in each language. A text that was kept before the person chose another
/// language is one of them.
pub fn in_every_language<R>(work: impl Fn() -> R) -> [R; Language::ALL.len()] {
    Language::ALL.map(|language| within(language, &work))
}

fn within<R>(language: Language, work: impl FnOnce() -> R) -> R {
    struct Before(Option<Language>);

    impl Drop for Before {
        fn drop(&mut self) {
            OF_THIS_WORK.set(self.0);
        }
    }

    let _before = Before(OF_THIS_WORK.replace(Some(language)));
    work()
}

/// The language in use. Tests have English.
pub fn current() -> Language {
    if let Some(language) = OF_THIS_WORK.get() {
        return language;
    }
    match CURRENT.load(Ordering::Relaxed) {
        1 => Language::Portuguese,
        _ => Language::English,
    }
}

/// Changes the language of every text from now on. What is on the screen has to be drawn again.
pub fn set_current(language: Language) {
    CURRENT.store(language as u8, Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    #[test]
    fn reads_what_systems_call_a_language() {
        assert_eq!(
            Language::from_tag("pt_BR.UTF-8"),
            Some(Language::Portuguese)
        );
        assert_eq!(Language::from_tag("PT"), Some(Language::Portuguese));
        assert_eq!(Language::from_tag("en-GB"), Some(Language::English));
        assert_eq!(Language::from_tag("ptx"), None);
        assert_eq!(Language::from_tag("C"), None);
    }
}
