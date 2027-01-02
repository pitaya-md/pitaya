use std::ops::Range;

use json_canvas::{Says, Written};
use markdown::{Document, Patch, PropertyChange, Replacement, Value, patch_frontmatter};
use vault::VaultPath;

use crate::{
    LinkSyntax, Note, Snapshot,
    extract::{
        SourceLink, SourceSubpath, body_links, card_subpath, properties_of, with_property_links,
    },
    index::is_canvas,
    snapshot::{File, FileId, Match},
    spelling::{Escaping, encode_path, path_end, protect_fragment, relative_path, wiki_target},
    target::Target,
};

/// A link that no longer leads to its note, because no text for it exists that would.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnwritableLink {
    /// The note with the link, at its path after the change.
    pub path: VaultPath,
    /// The link as the note has it.
    pub text: String,
}

/// A change after which links need another text to lead where they led before.
#[derive(Clone)]
pub(crate) enum Relinking {
    Files(Box<FilesChange>),
    Heading(Box<HeadingChange>),
}

#[derive(Clone)]
pub(crate) struct FilesChange {
    pub before: Snapshot,
    pub after: Snapshot,
}

#[derive(Clone)]
pub(crate) struct HeadingChange {
    pub files: Snapshot,
    /// The note with the heading.
    pub note: FileId,
    pub before: Note,
    pub after: Note,
    /// The place of the heading among those of the note.
    pub heading: usize,
    /// The change to the heading itself.
    pub renaming: Replacement,
}

/// What to do with one link.
enum Relink {
    Keep,
    Replace(Range<usize>, String),
    /// A Markdown link in place of a wikilink that cannot have the new name.
    Rewrite(String),
    Unwritable,
}

/// The note that has the links, before and after the change.
#[derive(Clone, Copy)]
pub(crate) struct Place<'a> {
    pub before: &'a VaultPath,
    pub after: &'a VaultPath,
}

impl Relinking {
    /// The change to a note or a canvas that keeps its links right, with the links for which that
    /// failed.
    pub fn patch(&self, source: &str, place: Place<'_>) -> (Patch, Vec<UnwritableLink>) {
        match is_canvas(place.before) {
            true => self.patch_canvas(source, place),
            false => self.patch_note(source, place),
        }
    }

    /// Only changes the texts that need it. All else in the file stays as another app wrote it, and
    /// a file that is not valid has no change.
    fn patch_canvas(&self, source: &str, place: Place<'_>) -> (Patch, Vec<UnwritableLink>) {
        let mut replacements = Vec::new();
        let mut unwritable = Vec::new();
        let mut replace = |old: &Written, new: &str| {
            replacements.push(Replacement {
                range: old.range.clone(),
                text: old.with(new),
            });
        };
        for card in json_canvas::cards(source).unwrap_or_default() {
            let (path, subpath) = match card.says {
                Says::Text(text) => {
                    let (patch, links) = self.patch_note(&text.text, place);
                    unwritable.extend(links);
                    if !patch.is_empty() {
                        replace(&text, &patch.apply(&text.text));
                    }
                    continue;
                }
                Says::File { path, subpath } => (path, subpath),
                Says::Group {
                    background: Some(path),
                    ..
                } => (path, None),
                Says::Group { .. } | Says::Link(_) => continue,
            };
            match self {
                Self::Files(change) => {
                    let FilesChange { before, after } = &**change;
                    let id =
                        destination_to_restore(before, after, LinkSyntax::Card, &path.text, place);
                    if let Some(file) = id.and_then(|id| after.file(id)) {
                        replace(&path, file.path.as_str());
                    }
                }
                Self::Heading(change) => {
                    let Some(subpath) = subpath else {
                        continue;
                    };
                    let link = SourceLink {
                        syntax: LinkSyntax::Card,
                        is_embed: true,
                        is_shown: true,
                        range: 0..0,
                        target_range: 0..0,
                        target: path.text.as_str().into(),
                        subpath: card_subpath(&subpath.text),
                        subpath_range: Some(0..subpath.text.len()),
                        alias: None,
                    };
                    match change.relink(&link, &subpath.text, place) {
                        Relink::Keep => {}
                        Relink::Replace(_, text) => replace(&subpath, &format!("#{text}")),
                        Relink::Rewrite(_) | Relink::Unwritable => {
                            unwritable.push(UnwritableLink {
                                path: place.after.clone(),
                                text: format!("{}{}", path.text, subpath.text),
                            });
                        }
                    }
                }
            }
        }
        (Patch::new(replacements).unwrap_or_default(), unwritable)
    }

    fn patch_note(&self, source: &str, place: Place<'_>) -> (Patch, Vec<UnwritableLink>) {
        let mut unwritable = Vec::new();
        let mut give_up = |text: &str| {
            unwritable.push(UnwritableLink {
                path: place.after.clone(),
                text: text.to_owned(),
            });
        };
        let Ok(document) = Document::parse(source) else {
            return (Patch::default(), unwritable);
        };
        let mut replacements = Vec::new();
        for property in properties_of(document.frontmatter()) {
            let mut is_changed = false;
            let value = map_strings(&property.value, &mut |text| {
                let changed = with_property_links(text, |links| {
                    let mut parts = Vec::new();
                    for link in &links {
                        match self.relink(link, text, place) {
                            Relink::Keep => {}
                            Relink::Replace(range, text) => parts.push(Replacement { range, text }),
                            Relink::Rewrite(_) | Relink::Unwritable => {
                                give_up(&text[link.range.clone()]);
                            }
                        }
                    }
                    Patch::new(parts).filter(|patch| !patch.is_empty())
                });
                let changed = changed.flatten()?;
                is_changed = true;
                Some(changed.apply(text))
            });
            if !is_changed {
                continue;
            }
            let change = PropertyChange::Set {
                key: property.key.clone(),
                value,
            };
            match patch_frontmatter(source, &[change]) {
                Ok(patch) => replacements.extend_from_slice(patch.replacements()),
                Err(_) => give_up(&source[property.value_range.clone()]),
            }
        }
        for link in body_links(&document, source) {
            match self.relink(&link, source, place) {
                Relink::Keep => {}
                Relink::Replace(range, text) => replacements.push(Replacement { range, text }),
                Relink::Rewrite(text) => replacements.push(Replacement {
                    range: link.range,
                    text,
                }),
                Relink::Unwritable => give_up(&source[link.range]),
            }
        }
        if let Self::Heading(change) = self
            && change.files.id(place.before) == Some(change.note)
        {
            replacements.push(change.renaming.clone());
        }
        match Patch::new(replacements) {
            Some(patch) => (patch, unwritable),
            None => {
                give_up(source.lines().next().unwrap_or_default());
                (Patch::default(), unwritable)
            }
        }
    }

    fn relink(&self, link: &SourceLink<'_>, source: &str, place: Place<'_>) -> Relink {
        match self {
            Self::Files(change) => {
                let FilesChange { before, after } = &**change;
                let Some(id) =
                    destination_to_restore(before, after, link.syntax, &link.target, place)
                else {
                    return Relink::Keep;
                };
                relink_file(before, after, id, link, source, place).unwrap_or(Relink::Unwritable)
            }
            Self::Heading(change) => change.relink(link, source, place),
        }
    }
}

/// The file that a link led to, when the link has to change to lead there still. A path that is no
/// longer exact changes too, although its name alone would still find the file.
pub(crate) fn destination_to_restore(
    before: &Snapshot,
    after: &Snapshot,
    syntax: LinkSyntax,
    target: &str,
    place: Place<'_>,
) -> Option<FileId> {
    let old = before.find(syntax, target, place.before)?;
    let new = Target::of(syntax, target, place.after).and_then(|target| after.resolve(&target));
    let is_right = new.is_some_and(|new| {
        let names_path =
            target.contains('/') || old.by == Match::Near || syntax == LinkSyntax::Card;
        new.file == old.file && (new.by >= old.by || !names_path)
    });
    (!is_right).then_some(old.file)
}

fn relink_file(
    before: &Snapshot,
    after: &Snapshot,
    id: FileId,
    link: &SourceLink<'_>,
    source: &str,
    place: Place<'_>,
) -> Option<Relink> {
    let file = after.file(id)?;
    let by = before
        .resolve(&Target::of(link.syntax, &link.target, place.before)?)?
        .by;
    let target = link.target.trim();
    let lead = ["./", "/"]
        .into_iter()
        .find(|lead| target.starts_with(lead))
        .unwrap_or_default();
    let has_extension = target.to_ascii_lowercase().ends_with(".md");
    let keep_extension = has_extension || !file.path.is_markdown();
    let parts = match target[lead.len()..].split('/').count() {
        count if by == Match::Path && (count > 1 || !lead.is_empty()) => usize::MAX,
        count => count,
    };
    if link.syntax == LinkSyntax::Wiki {
        let text = wiki_target(after, id, parts, lead, keep_extension);
        return match text {
            Some(text) => Some(Relink::Replace(link.target_range.clone(), text)),
            None if !link.is_shown => None,
            None => markdown_link(after, id, file, link, source, place).map(Relink::Rewrite),
        };
    }

    let relative = || {
        let path = match file.path.as_str() {
            path if keep_extension => path,
            path => &path[..path.len() - ".md".len()],
        };
        let path = relative_path(place.after, path);
        let lead = if lead == "./" && !path.starts_with("../") {
            lead
        } else {
            ""
        };
        format!("{lead}{path}")
    };
    let from_root = || {
        path_end(
            after,
            id,
            (link.syntax, place.after),
            parts,
            lead,
            keep_extension,
        )
    };
    let leads_there = |text: &String| {
        Target::markdown(text, place.after)
            .and_then(|target| after.resolve(&target))
            .is_some_and(|found| found.file == id)
    };
    let preferred = if by == Match::Near {
        Some(relative())
    } else {
        from_root().or_else(|| Some(relative()))
    };
    let text = preferred.filter(leads_there)?;
    let raw = &source[link.target_range.clone()];
    let escaping = Escaping {
        in_brackets: source[..link.target_range.start].ends_with('<'),
        is_ascii: raw.is_ascii() && !link.target.is_ascii(),
    };
    let unescaped = markdown::unescape(raw);
    let fragment = unescaped.split_once('#').map(|(_, fragment)| fragment);
    let fragment = fragment.map(|fragment| format!("#{}", protect_fragment(fragment)));
    let text = encode_path(&text, escaping) + &fragment.unwrap_or_default();
    Some(Relink::Replace(link.target_range.clone(), text))
}

fn markdown_link(
    after: &Snapshot,
    id: FileId,
    file: &File,
    link: &SourceLink<'_>,
    source: &str,
    place: Place<'_>,
) -> Option<String> {
    let path = relative_path(place.after, file.path.as_str());
    let found = after.resolve(&Target::markdown(&path, place.after)?)?;
    if found.file != id {
        return None;
    }
    let escaping = Escaping {
        in_brackets: false,
        is_ascii: false,
    };
    let fragment = link.subpath.as_ref().map(|subpath| match subpath {
        SourceSubpath::Heading(text) => format!("#{}", encode_path(text, escaping)),
        SourceSubpath::Block(id) => format!("#^{id}"),
    });
    let label = match &link.alias {
        Some(alias) => &source[alias.clone()],
        None => link.target.trim(),
    };
    let label = label.replace('[', "\\[").replace(']', "\\]");
    let mark = if link.is_embed { "!" } else { "" };
    let path = encode_path(&path, escaping);
    Some(format!(
        "{mark}[{label}]({path}{})",
        fragment.unwrap_or_default()
    ))
}

impl HeadingChange {
    fn relink(&self, link: &SourceLink<'_>, source: &str, place: Place<'_>) -> Relink {
        let Some(SourceSubpath::Heading(text)) = &link.subpath else {
            return Relink::Keep;
        };
        let leads_here = if link.target.trim().is_empty() {
            self.files.id(place.before) == Some(self.note)
        } else {
            Target::of(link.syntax, &link.target, place.before)
                .and_then(|target| self.files.resolve(&target))
                .is_some_and(|found| found.file == self.note)
        };
        let Some(named) = leads_here
            .then(|| self.before.heading_places(text))
            .flatten()
        else {
            return Relink::Keep;
        };
        let destination = named.last();
        if !named.contains(&self.heading)
            && self.after.heading_places(text).as_ref() == Some(&named)
        {
            return Relink::Keep;
        }
        let parts = text.split('#').filter(|part| !part.trim().is_empty());
        let renamed: Vec<_> = parts
            .zip(&named)
            .map(|(part, place)| match *place == self.heading {
                true => self.after.heading_subpath(&[*place]),
                false => part.to_owned(),
            })
            .collect();
        let parents = self.after.heading_parents(destination.copied());
        let texts = [renamed.join("#"), self.after.heading_subpath(&parents)];
        let new_text = texts.into_iter().find(|text| {
            let found = self.after.heading_places(text);
            found.is_some_and(|found| found.last() == destination)
        });
        let Some(new_text) = new_text else {
            return Relink::Unwritable;
        };
        match &link.subpath_range {
            Some(range) => Relink::Replace(range.clone(), new_text),
            None => {
                let raw = &source[link.target_range.clone()];
                let path = raw.split_once('#').map_or(raw, |(path, _)| path);
                let escaping = Escaping {
                    in_brackets: false,
                    is_ascii: raw.is_ascii() && !text.is_ascii(),
                };
                let parts = new_text.split('#');
                let parts: Vec<_> = parts.map(|part| encode_path(part, escaping)).collect();
                Relink::Replace(
                    link.target_range.clone(),
                    format!("{path}#{}", parts.join("#")),
                )
            }
        }
    }
}

/// A copy of a value in which `change` gave some texts another one.
fn map_strings(value: &Value, change: &mut impl FnMut(&str) -> Option<String>) -> Value {
    match value {
        Value::String(text) => Value::String(change(text).unwrap_or_else(|| text.clone())),
        Value::List(items) => {
            let items = items.iter().map(|item| map_strings(item, change));
            Value::List(items.collect())
        }
        Value::Map(entries) => {
            let entries = entries.iter();
            let entries = entries.map(|(key, value)| (key.clone(), map_strings(value, change)));
            Value::Map(entries.collect())
        }
        Value::Null | Value::Bool(_) | Value::Integer(_) | Value::Float(_) => value.clone(),
    }
}
