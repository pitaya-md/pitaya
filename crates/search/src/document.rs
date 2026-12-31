use std::{
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use crate::fold::fold;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Document {
    pub id: String,
    pub title: String,
    /// Relative to the vault, with `/` separators.
    pub path: String,
    /// Markdown without the frontmatter.
    pub body: String,
    pub tags: Vec<String>,
    /// `aliases` ranks above the body. Every other property ranks with it.
    pub properties: Vec<(String, String)>,
    pub modified: SystemTime,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Note {
    pub id: Arc<str>,
    /// Shares the text of the id when they are the same, as in a vault.
    pub path: Arc<str>,
    pub modified: SystemTime,
    texts: Texts,
}

/// The short texts of a note in one string, because a large vault has many notes.
#[derive(Debug, PartialEq, Eq)]
struct Texts {
    text: Box<str>,
    title: Part,
    /// With a line for each.
    tags: Part,
    folded_title: Part,
    folded_tags: Part,
    folded_folder: Part,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Part {
    start: u32,
    end: u32,
}

impl Note {
    pub(crate) fn new(id: &str, title: &str, path: &str, tags: &str, modified: Modified) -> Self {
        let id = Arc::from(id);
        let folder = path.rfind('/').map_or("", |separator| &path[..=separator]);
        Self {
            path: match *id == *path {
                true => Arc::clone(&id),
                false => path.into(),
            },
            id,
            modified: modified.into(),
            texts: Texts::new(title, tags, folder),
        }
    }

    pub fn title(&self) -> &str {
        self.texts.get(self.texts.title)
    }

    pub fn tags(&self) -> impl Iterator<Item = &str> {
        self.texts.get(self.texts.tags).lines()
    }

    pub(crate) fn folded_title(&self) -> &str {
        self.texts.get(self.texts.folded_title)
    }

    pub(crate) fn folded_tags(&self) -> &str {
        self.texts.get(self.texts.folded_tags)
    }

    /// Ends with a separator, except for the root of the vault.
    pub(crate) fn folded_folder(&self) -> &str {
        self.texts.get(self.texts.folded_folder)
    }
}

impl Texts {
    fn new(title: &str, tags: &str, folder: &str) -> Self {
        let mut text = String::with_capacity(2 * (title.len() + tags.len()) + folder.len());
        let mut push = |part: &str| {
            let start = text.len() as u32;
            text.push_str(part);
            Part {
                start,
                end: text.len() as u32,
            }
        };
        let mut push_both = |part: &str| {
            let folded = fold(part);
            let kept = push(part);
            let is_same = folded == part;
            (kept, if is_same { kept } else { push(&folded) })
        };
        let (title, folded_title) = push_both(title);
        let (tags, folded_tags) = push_both(tags);
        Self {
            folded_folder: push(&fold(folder)),
            text: text.into(),
            title,
            tags,
            folded_title,
            folded_tags,
        }
    }

    fn get(&self, part: Part) -> &str {
        &self.text[part.start as usize..part.end as usize]
    }
}

/// Whole nanoseconds since the Unix epoch, the precision that the index file keeps.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Modified(pub u64);

impl From<SystemTime> for Modified {
    fn from(time: SystemTime) -> Self {
        let elapsed = time.duration_since(UNIX_EPOCH).unwrap_or_default();
        Self(u64::try_from(elapsed.as_nanos()).unwrap_or(u64::MAX))
    }
}

impl From<Modified> for SystemTime {
    fn from(modified: Modified) -> Self {
        UNIX_EPOCH + Duration::from_nanos(modified.0)
    }
}
