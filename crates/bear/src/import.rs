use language::tr;
use std::{collections::BTreeSet, fs, path::Path, time::SystemTime};

use import::{
    Findings, Import, ImportError, LeftOutReason, Links, Target, Written, day, is_exceeded,
    portable, set_times,
};
use markdown::{PropertyChange, Value, patch_frontmatter};
use notes_index::IncomingLinks;

use crate::{
    Finding, Source,
    source::{Item, Note},
    text::Writer,
};

/// A note with more text than this is not one that a person wrote.
const LARGEST_NOTE: u64 = 64 << 20;

/// Writes every note of `source` into the vault, with the files that belong to them. What is there when
/// it stops before the end stays.
pub fn import(source: &Source, target: &Target) -> Result<Import, ImportError> {
    let plan = target.plan(&source.items)?;
    let write = |item: &Item, location: &Path| match &item.note {
        Some(note) => write_note(source, &plan.links, item, note, location),
        None => {
            let copied = source
                .archive
                .copy(&item.entry, location, &source.allowance)?;
            Ok(copied.map(|()| (Findings::default(), Vec::new())))
        }
    };
    let (mut import, written) = target.bring(&plan, &source.items, &[], write)?;
    let mut findings = source.findings.clone();
    written.into_iter().for_each(|own| findings.merge(own));
    import.findings = findings.map(Finding::text);
    import.left_out.extend(source.left_out.iter().cloned());
    import.report("Bear", "", target);
    Ok(import)
}

fn write_note(
    source: &Source,
    links: &IncomingLinks,
    item: &Item,
    note: &Note,
    location: &Path,
) -> Written<Findings<Finding>> {
    let unreadable = |reason: String| Ok(Err(LeftOutReason::Unreadable(reason)));
    let text = source
        .archive
        .read(&item.entry, LARGEST_NOTE, &source.allowance);
    let text = match text {
        Ok(bytes) if bytes.len() as u64 == LARGEST_NOTE => {
            return unreadable(tr!("its text is too large").to_owned());
        }
        Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
        Err(error) if is_exceeded(&error) => return Err(ImportError::TooLarge),
        Err(error) => return unreadable(error.to_string()),
    };
    let mut writer = Writer {
        source,
        links: Links { links },
        note,
        findings: BTreeSet::new(),
    };
    let text = writer.text(&text);
    let text = match patch_frontmatter(&text, &properties(note)) {
        Ok(patch) => patch.apply(&text),
        Err(error) => return unreadable(error.to_string()),
    };
    let mut findings = Findings::default();
    for finding in writer.findings {
        findings.add(finding, note.title.clone());
    }
    fs::write(location, &text).map_err(|error| ImportError::write(location, error))?;
    let time = |time: Option<_>| time.map(SystemTime::from);
    set_times(location, time(note.created), time(note.changed));
    let needs = links.attachments(&item.path, &text);
    Ok(Ok((findings, needs)))
}

fn properties(note: &Note) -> Vec<PropertyChange> {
    let mut changes = Vec::new();
    let mut set = |key: &str, value| {
        let key = key.to_owned();
        changes.push(PropertyChange::Set { key, value });
    };
    if portable(&note.title) != note.title {
        let title = Value::String(note.title.clone());
        set("aliases", Value::List(vec![title]));
    }
    for (key, time) in [("created", note.created), ("updated", note.changed)] {
        if let Some(time) = time {
            set(key, Value::String(day(time)));
        }
    }
    changes
}
