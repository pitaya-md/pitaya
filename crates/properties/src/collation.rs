use std::{cmp::Ordering, fmt};

use icu_collator::{
    CollatorBorrowed, CollatorPreferences, options::CollatorOptions,
    preferences::CollationNumericOrdering,
};
use icu_locale_core::Locale;

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum CollationError {
    #[error("the locale is not a language tag")]
    InvalidLocale,
    #[error("the collation data of the locale cannot be loaded")]
    MissingData,
}

/// The alphabetical order of one locale.
pub struct Collation {
    plain: CollatorBorrowed<'static>,
    natural: CollatorBorrowed<'static>,
}

/// Bytes that compare in the natural order of the texts they come from.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SortKey(Box<[u8]>);

impl Collation {
    /// `locale` is a language tag such as `pt-BR`. `und` has the order for no language.
    pub fn new(locale: &str) -> Result<Self, CollationError> {
        let locale = Locale::try_from_str(locale).map_err(|_| CollationError::InvalidLocale)?;
        let collator = |numeric| {
            let mut preferences = CollatorPreferences::from(&locale);
            preferences.numeric_ordering = Some(numeric);
            CollatorBorrowed::try_new(preferences, CollatorOptions::default())
                .map_err(|_| CollationError::MissingData)
        };
        Ok(Self {
            plain: collator(CollationNumericOrdering::False)?,
            natural: collator(CollationNumericOrdering::True)?,
        })
    }

    /// Alphabetical order.
    pub fn compare(&self, left: &str, right: &str) -> Ordering {
        self.plain.compare(left, right)
    }

    /// Alphabetical order in which `Note 9` comes before `Note 10`.
    pub fn compare_natural(&self, left: &str, right: &str) -> Ordering {
        self.natural.compare(left, right)
    }

    pub fn natural_key(&self, text: &str) -> SortKey {
        let mut bytes = Vec::with_capacity(text.len() * 2 + 8);
        let Ok(()) = self.natural.write_sort_key_to(text, &mut bytes);
        SortKey(bytes.into_boxed_slice())
    }
}

impl fmt::Debug for Collation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Collation").finish_non_exhaustive()
    }
}
