use std::{
    collections::{BTreeSet, HashSet},
    fs::{self, File, FileTimes},
    io::{self, Read, Write},
    path::Path,
    time::SystemTime,
};

use import::{Findings, Import, ImportError, LeftOutReason, Links, Target, Written, portable};
use markdown::{PatchError, PropertyChange, Value, patch_frontmatter};
use md5::{Digest, Md5};

use crate::{
    Finding, Source,
    base64::Decoder,
    enml::{day, markdown},
    note::{Note, Resource},
    source::{Content, Item},
    xml::{Xml, XmlError},
};

/// A note with more text than this is not one that a person wrote.
const LARGEST_NOTE: u64 = 64 << 20;

/// Writes every note of `source` into the vault, with the files that belong to them. What is there when
/// it stops before the end stays.
pub fn import(source: &Source, target: &Target) -> Result<Import, ImportError> {
    let items = &source.items;
    let plan = target.plan(items)?;
    let links = Links { links: &plan.links };
    let write = |item: &Item, location: &Path| match &item.content {
        Content::Note(note) => write_note(source, links, item, note, location),
        Content::Attachment(resource) => {
            let copied = copy(source, item.file, resource, location)?;
            Ok(copied.map(|()| (Findings::default(), Vec::new())))
        }
    };
    let (mut import, written) = target.bring(&plan, items, &source.folders, write)?;
    let mut findings = Findings::default();
    written.into_iter().for_each(|own| findings.merge(own));
    import.findings = findings.map(Finding::text);
    import.left_out.extend(source.left_out.iter().cloned());
    import.report("Evernote", "", target);
    Ok(import)
}

fn unreadable(reason: impl ToString) -> LeftOutReason {
    LeftOutReason::Unreadable(reason.to_string())
}

fn write_note(
    source: &Source,
    links: Links<'_>,
    item: &Item,
    note: &Note,
    location: &Path,
) -> Written<Findings<Finding>> {
    if note.content.end - note.content.start > LARGEST_NOTE {
        return Ok(Err(unreadable("its text is too large")));
    }
    let content = source.part(item.file, &note.content);
    let content = content.map_err(XmlError::from);
    let content = match content.and_then(|part| Xml::new(part).rest()) {
        Ok(content) => content,
        Err(error) => return Ok(Err(unreadable(error))),
    };
    let (text, mut found) = markdown(source, links, note, &content);
    let mut findings = Findings::default();
    let changes = properties(note, &mut found, &mut findings);
    let text = match with_properties(text, &changes) {
        Ok(text) => text,
        Err(error) => return Ok(Err(unreadable(error))),
    };
    for finding in found {
        findings.add(finding, note.title.clone());
    }
    fs::write(location, &text).map_err(|error| ImportError::write(location, error))?;
    keep_times(note, location);
    let needs = links.links.attachments(&item.path, &text);
    Ok(Ok((findings, needs)))
}

fn with_properties(mut text: String, changes: &[PropertyChange]) -> Result<String, PatchError> {
    // A rule at the start would begin the properties.
    if text.lines().next() == Some("---") {
        text.replace_range(..3, "***");
    }
    Ok(patch_frontmatter(&text, changes)?.apply(&text))
}

fn properties(
    note: &Note,
    found: &mut BTreeSet<Finding>,
    findings: &mut Findings<Finding>,
) -> Vec<PropertyChange> {
    let mut changes = Vec::new();
    let mut set = |key: &str, value: Value| {
        let key = key.to_owned();
        changes.push(PropertyChange::Set { key, value });
    };
    if portable(&note.title) != note.title {
        let title = Value::String(note.title.clone());
        set("aliases", Value::List(vec![title]));
    }
    let mut known = HashSet::new();
    let mut tags = Vec::new();
    for tag in &note.tags {
        let name = tag_name(tag);
        if name != *tag {
            findings.add(Finding::Tag, tag.clone());
        }
        if !name.is_empty() && known.insert(name.to_lowercase()) {
            tags.push(Value::String(name));
        }
    }
    if !tags.is_empty() {
        set("tags", Value::List(tags));
    }
    if note.reminder.is_some() {
        found.insert(Finding::Reminder);
    }
    if note.has_place {
        found.insert(Finding::Place);
    }
    let texts = [
        ("created", note.created.map(day)),
        ("updated", note.updated.map(day)),
        ("reminder", note.reminder.map(day)),
        ("source", note.source.clone()),
        ("author", note.author.clone()),
    ];
    for (key, text) in texts {
        if let Some(text) = text {
            set(key, Value::String(text));
        }
    }
    changes
}

/// A tag as Pitaya reads it: letters, digits, `_`, `-` and `/`.
fn tag_name(tag: &str) -> String {
    let words = tag.split(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '-' | '/')));
    let words: Vec<_> = words.filter(|word| !word.is_empty()).collect();
    words.join("-").trim_matches('/').to_owned()
}

/// Notes that sort by date keep their order.
fn keep_times(note: &Note, location: &Path) {
    let Some(updated) = note.updated.or(note.created) else {
        return;
    };
    let times = FileTimes::new().set_modified(SystemTime::from(updated));
    #[cfg(any(target_vendor = "apple", windows))]
    let times = {
        #[cfg(target_vendor = "apple")]
        use std::os::darwin::fs::FileTimesExt;
        #[cfg(windows)]
        use std::os::windows::fs::FileTimesExt;
        times.set_created(SystemTime::from(note.created.unwrap_or(updated)))
    };
    let file = File::options().write(true).open(location);
    if let Err(error) = file.and_then(|file| file.set_times(times)) {
        log::warn!("could not set the times of {}: {error}", location.display());
    }
}

/// Copies a file of a note, and checks that it is the one that the note names.
fn copy(
    source: &Source,
    file: usize,
    resource: &Resource,
    location: &Path,
) -> Result<Result<(), LeftOutReason>, ImportError> {
    let mut reader = match source.part(file, &resource.data) {
        Ok(reader) => reader,
        Err(error) => return Ok(Err(unreadable(error))),
    };
    let failed = |error| ImportError::write(location, error);
    let mut copy = File::create_new(location).map_err(failed)?;
    let mut hash = Md5::new();
    let mut decoder = Decoder::default();
    let mut problem = None;
    let mut write = |bytes: &[u8]| {
        hash.update(bytes);
        copy.write_all(bytes).inspect_err(|error| {
            problem = Some(io::Error::from(error.kind()));
        })
    };
    let mut buffer = vec![0; 1 << 16];
    let mut decode = || loop {
        match reader.read(&mut buffer)? {
            0 => return std::mem::take(&mut decoder).finish(&mut write),
            count => decoder.push(&buffer[..count], &mut write)?,
        }
    };
    let decoded: io::Result<()> = decode();
    if let Some(problem) = problem {
        return Err(failed(problem));
    }
    Ok(match decoded {
        Err(error) => Err(unreadable(error)),
        Ok(()) if <[u8; 16]>::from(hash.finalize()) != resource.hash => {
            Err(unreadable("its data is damaged"))
        }
        Ok(()) => Ok(()),
    })
}
