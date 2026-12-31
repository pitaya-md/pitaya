use markdown::Value;

/// A list from the note. Items that this version cannot read keep their place and their content.
#[derive(Clone, Debug, PartialEq)]
pub struct Entries<T>(Vec<Entry<T>>);

#[derive(Clone, Debug, PartialEq)]
enum Entry<T> {
    Known(T),
    Unknown(Value),
}

impl<T> Entries<T> {
    pub fn iter(&self) -> impl DoubleEndedIterator<Item = &T> {
        self.0.iter().filter_map(Entry::known)
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut T> {
        self.0.iter_mut().filter_map(|entry| match entry {
            Entry::Known(item) => Some(item),
            Entry::Unknown(_) => None,
        })
    }

    pub fn len(&self) -> usize {
        self.iter().count()
    }

    /// Tells whether there is no item that this version can read.
    pub fn is_empty(&self) -> bool {
        self.iter().next().is_none()
    }

    pub fn push(&mut self, item: T) {
        self.0.push(Entry::Known(item));
    }

    pub fn retain(&mut self, mut keep: impl FnMut(&T) -> bool) {
        self.0.retain(|entry| entry.known().is_none_or(&mut keep));
    }

    pub(super) fn read(value: Value, mut read: impl FnMut(&Value) -> Option<T>) -> Self {
        let Value::List(items) = value else {
            return Self::default();
        };
        let entries = items
            .into_iter()
            .map(|item| read(&item).map_or(Entry::Unknown(item), Entry::Known));
        Self(entries.collect())
    }

    /// Returns nothing for an empty list, which notes do not store.
    pub(super) fn write(&self, write: impl Fn(&T) -> Value) -> Option<Value> {
        let items = self.0.iter().map(|entry| match entry {
            Entry::Known(item) => write(item),
            Entry::Unknown(value) => value.clone(),
        });
        (!self.0.is_empty()).then(|| Value::List(items.collect()))
    }

    pub(super) fn unknown(&self) -> impl Iterator<Item = &Value> {
        self.0.iter().filter_map(|entry| match entry {
            Entry::Known(_) => None,
            Entry::Unknown(value) => Some(value),
        })
    }
}

impl<T> Entry<T> {
    fn known(&self) -> Option<&T> {
        match self {
            Self::Known(item) => Some(item),
            Self::Unknown(_) => None,
        }
    }
}

impl<T> Default for Entries<T> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<T> FromIterator<T> for Entries<T> {
    fn from_iter<I: IntoIterator<Item = T>>(items: I) -> Self {
        Self(items.into_iter().map(Entry::Known).collect())
    }
}
