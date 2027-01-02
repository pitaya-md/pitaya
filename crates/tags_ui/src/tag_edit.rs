use language::tr;
use std::fmt;

use markdown::{
    Document, Frontmatter, Patch, PatchError, PropertyChange, Replacement, Value, patch_frontmatter,
};

const TAGS: &str = "tags";

/// A tag that a note can have, as the user wrote it and without `#`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TagName(String);

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum InvalidTag {
    #[error("{}", tr!("Enter a tag name"))]
    Empty,
    #[error("{}", tr!("Tags can’t contain spaces"))]
    Space,
    #[error("{}", tr!("Use / only between nested tag names"))]
    Slash,
    #[error("{}", tr!("A tag starts with a letter and has only letters, numbers, - and _"))]
    Character,
}

impl TagName {
    pub fn parse(text: &str) -> Result<Self, InvalidTag> {
        let name = text.trim();
        let name = name.strip_prefix('#').unwrap_or(name);
        if name.is_empty() {
            return Err(InvalidTag::Empty);
        }
        if name.contains(char::is_whitespace) {
            return Err(InvalidTag::Space);
        }
        if name.split('/').any(str::is_empty) {
            return Err(InvalidTag::Slash);
        }
        let source = format!("#{name}");
        let read = Document::parse(&source).map(|document| document.tag_names(&source));
        match read {
            Ok(names) if names == [name.to_lowercase()] => Ok(Self(name.to_owned())),
            _ => Err(InvalidTag::Character),
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// How the index and the colors know the tag.
    pub fn key(&self) -> String {
        self.0.to_lowercase()
    }
}

impl fmt::Display for TagName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{}", self.0)
    }
}

/// The tag after `from` became `to`, for `from` and the tags below it. All but `to` are lower case
/// or not, as they come.
pub fn renamed(tag: &str, from: &str, to: &str) -> Option<String> {
    let mut rest = tag.char_indices().map(|(at, _)| at).chain([tag.len()]);
    let end = rest.nth(from.chars().count())?;
    let is_same = tag[..end].to_lowercase() == from;
    let is_whole = matches!(tag[end..].chars().next(), None | Some('/'));
    (is_same && is_whole).then(|| format!("{to}{}", &tag[end..]))
}

fn listed(source: &str) -> Vec<Value> {
    let frontmatter = Frontmatter::read(source);
    match frontmatter.as_ref().and_then(|found| found.get(TAGS)) {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::List(tags)) => tags.clone(),
        Some(tag) => vec![tag.clone()],
    }
}

fn is_tag(value: &Value, key: &str) -> bool {
    value.to_text().to_lowercase() == key
}

/// Whether the properties of a note list the tag. The text can have it too.
pub fn is_listed(source: &str, tag: &TagName) -> bool {
    listed(source).iter().any(|value| is_tag(value, &tag.key()))
}

fn list(source: &str, tags: Vec<Value>) -> Result<Patch, PatchError> {
    let key = TAGS.to_owned();
    let change = match tags.is_empty() {
        true => PropertyChange::Remove { key },
        false => PropertyChange::Set {
            key,
            value: Value::List(tags),
        },
    };
    patch_frontmatter(source, &[change])
}

/// Adds the tag to the properties of a note, or takes it out of them.
pub fn set_listed(source: &str, tag: &TagName, is_on: bool) -> Result<Patch, PatchError> {
    let mut tags = listed(source);
    if tags.iter().any(|value| is_tag(value, &tag.key())) == is_on {
        return Ok(Patch::default());
    }
    match is_on {
        true => tags.push(Value::String(tag.0.clone())),
        false => tags.retain(|value| !is_tag(value, &tag.key())),
    }
    list(source, tags)
}

/// Renames a tag and those below it, in the properties and in the text. `from` is in lower case.
pub fn rename(source: &str, from: &str, to: &TagName) -> Result<Patch, PatchError> {
    let before = listed(source);
    let mut after: Vec<Value> = Vec::with_capacity(before.len());
    for value in &before {
        let new = renamed(&value.to_text(), from, to.as_str());
        let new = new.map_or_else(|| value.clone(), Value::String);
        let key = new.to_text().to_lowercase();
        if !after.iter().any(|value| is_tag(value, &key)) {
            after.push(new);
        }
    }
    let has_change = before
        .iter()
        .any(|value| renamed(&value.to_text(), from, to.as_str()).is_some());
    let properties = match has_change {
        true => list(source, after)?,
        false => Patch::default(),
    };
    let document = Document::parse(source).ok();
    let written = document.iter().flat_map(|document| document.tags());
    let written = written.filter_map(|tag| {
        let range = tag.resolve(tag.name);
        Some(Replacement {
            text: renamed(&source[range.clone()], from, to.as_str())?,
            range,
        })
    });
    let replacements = properties.replacements().iter().cloned().chain(written);
    Patch::new(replacements).ok_or_else(|| PatchError::Entangled(TAGS.to_owned()))
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    fn tag(name: &str) -> TagName {
        TagName::parse(name).unwrap()
    }

    #[test]
    fn a_rename_changes_the_tag_and_those_below_it() {
        let source = "---\ntags: [Work, home, job]\n---\n#work/plan and #workshop\n\n`#work`\n";
        let patch = rename(source, "work", &tag("Job")).unwrap();
        let expected = "---\ntags: [Job, home]\n---\n#Job/plan and #workshop\n\n`#work`\n";
        assert_eq!(patch.apply(source), expected);
    }
}
