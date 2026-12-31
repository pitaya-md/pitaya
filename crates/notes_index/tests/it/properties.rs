use std::collections::BTreeMap;

use crate::common::{Notes, path};
use markdown::Date;
use notes_index::{Index, Snapshot, Subpath};
use pretty_assertions::assert_eq;
use proptest::prelude::*;
use vault::VaultPath;

const FOLDERS: [&str; 5] = ["", "Work/", "work b/", "Work/deep/", "Work/Plan/"];
const NAMES: [&str; 9] = [
    "Plan.md",
    "plan.md",
    "Log.md",
    "Ação (1).md",
    "a b%20c.md",
    "x.md.md",
    "C# [1].md",
    "pic.png",
    "Plan",
];

fn file() -> impl Strategy<Value = String> {
    let folder = prop::sample::select(FOLDERS.as_slice());
    let name = prop::sample::select(NAMES.as_slice());
    (folder, name).prop_map(|(folder, name)| format!("{folder}{name}"))
}

/// Text for a link to a file that may exist, in one of the styles that notes use.
fn link() -> impl Strategy<Value = String> {
    (file(), 0..12u8, any::<bool>()).prop_map(|(file, style, has_heading)| {
        let short = file.strip_suffix(".md").unwrap_or(&file);
        let name = short.rsplit('/').next().unwrap_or(short);
        let heading = if has_heading { "#One" } else { "" };
        let encoded = file
            .replace('%', "%25")
            .replace(' ', "%20")
            .replace('#', "%23")
            .replace('(', "%28")
            .replace(')', "%29");
        match style {
            0 => format!("[[{name}{heading}]]"),
            1 => format!("[[{short}{heading}|text]]"),
            2 => format!("![[{file}]]"),
            3 => format!("[[/{short}]]"),
            4 => format!("[a]({encoded}{heading})"),
            5 => format!("[a](/{encoded})"),
            6 => format!("![a](../{encoded})"),
            7 => format!("[a](<./{}>)", file.replace('%', "%25").replace('#', "%23")),
            8 => format!("`[[{}]]`", name.to_uppercase()),
            9 => format!("\n\n| [[{name}\\|b]] |\n|---|\n\n"),
            10 => format!("\n\n[ref{name}]: {encoded}\n\n"),
            _ => format!("[a]({})", encoded.strip_suffix(".md").unwrap_or(&encoded)),
        }
    })
}

fn note() -> impl Strategy<Value = String> {
    let property = prop::option::of(file());
    let extra = prop::sample::select(vec![
        "#work",
        "#work/a @[[Ada]]",
        "\n- [ ] Do 📅 2026-10-05\n",
        "",
    ]);
    let links = prop::collection::vec(link(), 0..5);
    (property, extra, links).prop_map(|(property, extra, links)| {
        let yaml = property.map_or(String::new(), |file| {
            let name = file.strip_suffix(".md").unwrap_or(&file).to_owned();
            format!("---\nup: \"[[{name}]]\"\naliases: [Al, b]\n---\n")
        });
        format!("{yaml}# One\n{extra} {} ^id\n", links.join(" and "))
    })
}

fn files() -> impl Strategy<Value = BTreeMap<String, String>> {
    let files = prop::collection::btree_map(file(), note(), 1..9);
    files.prop_map(|files| {
        let mut kept: BTreeMap<String, String> = BTreeMap::new();
        for (path, text) in files {
            let folded = path.to_lowercase();
            let clashes = |other: &String| {
                let other = other.to_lowercase();
                other == folded
                    || other.starts_with(&format!("{folded}/"))
                    || folded.starts_with(&format!("{other}/"))
            };
            if !kept.keys().any(clashes) {
                kept.insert(path, text);
            }
        }
        kept
    })
}

fn open(files: &BTreeMap<String, String>) -> Notes {
    let files: Vec<_> = files
        .iter()
        .map(|(path, text)| (path.as_str(), text.as_str()))
        .collect();
    Notes::new(&files)
}

/// Everything that the index answers, in an order that does not depend on its history.
fn answers(snapshot: &Snapshot) -> String {
    let mut text = Vec::new();
    for (path, note) in snapshot.notes() {
        text.push(format!("{path}: {note:?}"));
        for link in note.links() {
            text.push(format!("{:?}", snapshot.follow(&link, path)));
        }
        text.push(format!("{:?}", snapshot.link_text(path)));
    }
    for file in FOLDERS
        .iter()
        .flat_map(|folder| NAMES.map(|name| format!("{folder}{name}")))
    {
        text.push(format!("{file} {:?}", snapshot.backlinks(&path(&file))));
        text.push(format!(
            "{:?}",
            snapshot.follow_wiki_link(&file, &path("From.md"))
        ));
    }
    let missing = snapshot.missing_notes().into_iter();
    text.extend(
        missing.map(|missing| format!("{} {:?}", missing.target.to_lowercase(), missing.sources)),
    );
    text.push(format!("{:?} {:?}", snapshot.tags(), snapshot.tag_tree()));
    text.push(format!("{:?}", snapshot.notes_with_tag("work")));
    text.push(format!("{:?}", snapshot.notes_with_property("up").len()));
    text.push(format!("{:?}", snapshot.notes_mentioning("Ada")));
    let today = Date::new(2026, 10, 5).unwrap();
    text.push(format!("{:?}", snapshot.group_tasks(today)));
    let cancel = search::CancelToken::new();
    let mut names: Vec<_> = snapshot
        .suggest_files("", &[], 1000, &cancel)
        .unwrap()
        .into_iter()
        .map(|file| format!("{:?}", (file.path, file.alias)))
        .collect();
    names.sort();
    text.extend(names);
    text.join("\n")
}

#[derive(Clone, Debug)]
enum Event {
    Write(String, String),
    Delete(prop::sample::Index),
    Rename(prop::sample::Index, String),
    RenameFolder(prop::sample::Index, String),
    Restart,
}

fn event() -> impl Strategy<Value = Event> {
    let folder = prop::sample::select(vec!["Work", "New", "Work/deep", "Other/x"]);
    prop_oneof![
        4 => (file(), note()).prop_map(|(file, note)| Event::Write(file, note)),
        1 => any::<prop::sample::Index>().prop_map(Event::Delete),
        2 => (any::<prop::sample::Index>(), file()).prop_map(|(from, to)| Event::Rename(from, to)),
        2 => (any::<prop::sample::Index>(), folder)
            .prop_map(|(from, to)| Event::RenameFolder(from, to.to_owned())),
        1 => Just(Event::Restart),
    ]
}

fn entries(notes: &Notes, is_folder: bool) -> Vec<VaultPath> {
    let snapshot = notes.vault.snapshot();
    let entries = snapshot.entries();
    entries
        .filter(|entry| entry.is_folder() == is_folder)
        .map(|entry| entry.path().clone())
        .collect()
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 32,
        failure_persistence: None,
        max_shrink_iters: 200,
        ..ProptestConfig::default()
    })]

    #[test]
    fn an_updated_index_equals_a_fresh_one(files in files(), events in prop::collection::vec(event(), 1..12)) {
        let mut notes = open(&files);
        for event in events {
            match event {
                Event::Write(file, text) => {
                    let file = path(&file);
                    match notes.vault.read(&file) {
                        Ok(note) => drop(notes.vault.edit(&file, note.revision, &text)),
                        Err(_) => drop(notes.vault.create(&file, &text)),
                    }
                }
                Event::Delete(index) => {
                    let all = entries(&notes, false);
                    if !all.is_empty() {
                        notes.vault.delete(index.get(&all)).unwrap();
                    }
                }
                Event::Rename(index, to) => {
                    let all = entries(&notes, false);
                    if !all.is_empty() {
                        drop(notes.vault.rename(index.get(&all), &path(&to)));
                    }
                }
                Event::RenameFolder(index, to) => {
                    let all = entries(&notes, true);
                    if !all.is_empty() {
                        drop(notes.vault.rename(index.get(&all), &path(&to)));
                    }
                }
                Event::Restart => {
                    notes.snapshot();
                    std::fs::remove_file(notes.folder.path().join(".pitaya/cache/notes.index")).ok();
                    notes.index.save().unwrap();
                    notes = notes.reopen();
                }
            }
            notes.snapshot();
        }
        std::fs::remove_file(notes.folder.path().join(".pitaya/cache/notes.index")).ok();
        let mut fresh = Index::open(notes.vault.clone(), &notes.vault.snapshot()).unwrap();
        while fresh.read_batch() {}
        assert_eq!(answers(&notes.snapshot()), answers(&fresh.snapshot()));
    }

    #[test]
    fn every_link_leads_to_the_same_file_after_a_rename(
        files in files(),
        from in any::<prop::sample::Index>(),
        to in file(),
        folder in prop::option::of((any::<prop::sample::Index>(), prop::sample::select(vec!["New", "Work/Log", "deep", "plan"]))),
    ) {
        let mut notes = open(&files);
        let folders = entries(&notes, true);
        let (from, to) = match folder {
            Some((index, to)) if !folders.is_empty() => (index.get(&folders).clone(), path(to)),
            _ => {
                let from = from.get(&entries(&notes, false)).clone();
                if from.split_extension().1 != path(&to).split_extension().1 {
                    return Ok(());
                }
                (from, path(&to))
            }
        };
        let moved = |file: &VaultPath| match file.as_str().strip_prefix(from.as_str()) {
            Some("") => to.clone(),
            Some(rest) if rest.starts_with('/') => path(&format!("{to}{rest}")),
            _ => file.clone(),
        };
        let destinations = |snapshot: &Snapshot, moved: &dyn Fn(&VaultPath) -> VaultPath| {
            let mut found = BTreeMap::new();
            for (path, note) in snapshot.notes() {
                let links = note.links().map(|link| {
                    let heading = match link.subpath {
                        Some(Subpath::Heading(text)) => Some(text.to_owned()),
                        _ => None,
                    };
                    (snapshot.follow(&link, path).map(moved), link.is_embed, heading)
                });
                found.insert(moved(path), links.collect::<Vec<_>>());
            }
            found
        };
        let snapshot = notes.snapshot();
        let mut before = destinations(&snapshot, &moved);
        let Ok(plan) = snapshot.plan_rename(&notes.vault, &from, &to) else {
            return Ok(());
        };
        let is_unwritable = |note: &VaultPath, source: &str, link: &notes_index::Link<'_>| {
            plan.unwritable().iter().any(|unwritable| {
                let is_same = link.property.is_some() || unwritable.text == source[link.range.clone()];
                unwritable.path == *note && is_same
            })
        };
        for (path, note) in snapshot.notes() {
            let source = notes.text(path.as_str());
            let path = moved(path);
            for (place, link) in note.links().enumerate() {
                if is_unwritable(&path, &source, &link) {
                    before.get_mut(&path).unwrap()[place].0 = None;
                }
            }
        }
        let Ok(report) = plan.apply(&notes.vault) else {
            return Ok(());
        };
        prop_assert!(report.failed.is_empty(), "{:?}", report);
        let after = destinations(&notes.snapshot(), &VaultPath::clone);
        prop_assert_eq!(before.keys().collect::<Vec<_>>(), after.keys().collect::<Vec<_>>());
        for (note, links) in &before {
            prop_assert_eq!(links.len(), after[note].len());
            for (before, after) in links.iter().zip(&after[note]) {
                if before.0.is_some() {
                    prop_assert_eq!(before, after, "in {}: {}", note, notes.text(note.as_str()));
                }
            }
        }
    }
}
