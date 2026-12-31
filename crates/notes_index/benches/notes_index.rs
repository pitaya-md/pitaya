//! Measures the index of a vault of 50,000 notes in a temporary folder, or of the vault at the
//! folder that is given. `memory <folder>` measures one warm start in a process of its own.

use std::{
    env,
    error::Error,
    fmt::Write as _,
    fs,
    hint::black_box,
    path::Path,
    process::Command,
    time::{Duration, Instant},
};

use markdown::Date;
use notes_index::{Index, Snapshot};
use search::CancelToken;
use vault::{Vault, VaultPath};

const NOTES: usize = 50_000;
const NOTES_PER_FOLDER: usize = 100;
const HUB_LINKS: usize = 1_000;
const RUNS: usize = 7;
const QUERY_RUNS: usize = 101;
const CACHE: &str = ".pitaya/cache/notes.index";

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

fn main() -> Outcome {
    let arguments: Vec<String> = env::args()
        .skip(1)
        .filter(|argument| argument != "--bench")
        .collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    match arguments[..] {
        ["memory", folder] => {
            let (vault, _events) = Vault::open(folder)?;
            let files = vault.snapshot();
            let before = resident_kilobytes()?;
            let mut index = Index::open(vault, &files)?;
            let snapshot = index.snapshot();
            let after = resident_kilobytes()?;
            println!(
                "memory           {} MB resident, {} MB of it the index",
                after / 1024,
                (after - before) / 1024
            );
            drop(snapshot);
            Ok(())
        }
        [folder] => measure(Path::new(folder)),
        _ => {
            let folder = tempfile::tempdir()?;
            generate(folder.path())?;
            measure(folder.path())
        }
    }
}

fn resident_kilobytes() -> Outcome<usize> {
    let process = std::process::id().to_string();
    let output = Command::new("ps")
        .args(["-o", "rss=", "-p", &process])
        .output()?;
    Ok(String::from_utf8(output.stdout)?.trim().parse()?)
}

fn note_path(index: usize) -> String {
    format!("Project {}/Note {index}.md", index / NOTES_PER_FOLDER)
}

/// A third of the lines have a link. Some notes have tasks, tags, aliases and properties.
fn generate(root: &Path) -> Outcome {
    let mut text = String::new();
    for index in 0..NOTES {
        let location = root.join(note_path(index));
        if index % NOTES_PER_FOLDER == 0
            && let Some(folder) = location.parent()
        {
            fs::create_dir_all(folder)?;
        }
        text.clear();
        writeln!(text, "---\nstatus: open\ntags: [area/{}]", index % 300)?;
        if index % 10 == 0 {
            writeln!(
                text,
                "aliases: [Alias {index}]\nparent: \"[[Note {}]]\"",
                index / 10
            )?;
        }
        writeln!(
            text,
            "---\n# Note {index}\n\nAn introduction with some words.\n"
        )?;
        for line in 0..index % 24 {
            match line % 6 {
                0 => writeln!(text, "## Part {line}\n")?,
                1 => writeln!(
                    text,
                    "Line {line} links to [[Note {}]] here.",
                    index * 7 % NOTES
                )?,
                2 => writeln!(
                    text,
                    "A plain sentence without any link in it, #tag{}.",
                    index % 50
                )?,
                3 => writeln!(text, "See [this](../Project {}/Note.md).", index % 500)?,
                4 if index % 5 == 0 => {
                    writeln!(text, "- [ ] Task {index} 📅 2026-10-{:02}", index % 28 + 1)?
                }
                _ => writeln!(text, "Another sentence, with *emphasis* and `code`.")?,
            }
        }
        if index % (NOTES / HUB_LINKS) == 0 {
            writeln!(text, "Part of [[Hub]].")?;
        }
        fs::write(location, &text)?;
    }
    fs::write(root.join("Hub.md"), "# Hub\n")?;
    Ok(())
}

fn build(vault: &Vault) -> Outcome<Index> {
    let mut index = Index::open(vault.clone(), &vault.snapshot())?;
    while index.read_batch() {}
    Ok(index)
}

fn measure(root: &Path) -> Outcome {
    let (vault, events) = Vault::open(root)?;
    let mut builds = Vec::new();
    let mut saves = Vec::new();
    for _ in 0..RUNS {
        fs::remove_file(root.join(CACHE)).ok();
        let started = Instant::now();
        let mut index = build(&vault)?;
        let snapshot = index.snapshot();
        builds.push(started.elapsed());
        assert_eq!(snapshot.waiting(), 0);
        let started = Instant::now();
        index.save()?;
        saves.push(started.elapsed());
    }
    report("first build", builds);
    report("save", saves);
    let size = fs::metadata(root.join(CACHE))?.len();
    println!("saved index      {} MB", size >> 20);

    let mut starts = Vec::new();
    for _ in 0..RUNS {
        let started = Instant::now();
        let mut index = Index::open(vault.clone(), &vault.snapshot())?;
        let snapshot = index.snapshot();
        starts.push(started.elapsed());
        assert_eq!(snapshot.waiting(), 0);
    }
    report("warm start", starts);

    let mut index = build(&vault)?;
    let mut edits = Vec::new();
    for number in 0..QUERY_RUNS {
        let path = VaultPath::parse(&note_path(number * 97))?;
        let note = vault.read(&path)?;
        let text = format!("{}\nedit #new{number} [[Note {number}]]\n", note.text);
        vault.edit(&path, note.revision, &text)?;
        let held = index.snapshot();
        let started = Instant::now();
        while let Ok(event) = events.try_recv() {
            index.apply(&event);
        }
        while index.read_batch() {}
        black_box(index.snapshot());
        edits.push(started.elapsed());
        drop(held);
    }
    report("one edit", edits);
    let snapshot = index.snapshot();
    measure_queries(&snapshot)?;
    measure_rename(&vault, &snapshot)?;
    drop((index, vault, events));
    let output = Command::new(env::current_exe()?)
        .arg("memory")
        .arg(root)
        .output()?;
    print!("{}", String::from_utf8(output.stdout)?);
    Ok(())
}

fn measure_queries(snapshot: &Snapshot) -> Outcome {
    let cancel = CancelToken::new();
    let hub = VaultPath::parse("Hub.md")?;
    let note = VaultPath::parse(&note_path(700))?;
    let recent = [note.clone(), hub.clone()];
    let today = Date::new(2026, 10, 14).ok_or("a date")?;
    query("clone", || snapshot.clone().waiting());
    query("follow a link", || {
        snapshot.follow_wiki_link("Project 7/Note 700", &hub)
    });
    query("backlinks, few", || snapshot.backlinks(&note).len());
    query("backlinks, 1,000", || snapshot.backlinks(&hub).len());
    query("missing notes", || snapshot.missing_notes().len());
    query("notes with a tag", || {
        snapshot.notes_with_tag("area/7").len()
    });
    query("task groups", || snapshot.group_tasks(today).today.len());
    query("by property", || {
        snapshot.notes_with_property("parent").len()
    });
    for typed in ["", "n", "note 12", "alias 120", "zzz"] {
        query(&format!("[[{typed}"), || {
            snapshot
                .suggest_files(typed, &recent, 50, &cancel)
                .map(|found| found.len())
        });
    }
    query("#ar", || {
        snapshot
            .suggest_tags("ar", 50, &cancel)
            .map(|found| found.len())
    });
    let started = Instant::now();
    black_box(snapshot.tag_tree());
    println!("tag tree, first  {:.1?}", started.elapsed());
    Ok(())
}

fn query<T>(name: &str, run: impl Fn() -> T) {
    let runs = (0..QUERY_RUNS).map(|_| {
        let started = Instant::now();
        black_box(run());
        started.elapsed()
    });
    report(name, runs.collect());
}

fn measure_rename(vault: &Vault, snapshot: &Snapshot) -> Outcome {
    let (from, to) = (VaultPath::parse("Hub.md")?, VaultPath::parse("Center.md")?);
    let started = Instant::now();
    let plan = snapshot.plan_rename(vault, &from, &to)?;
    let planned = started.elapsed();
    let notes = plan.edits().len();
    let started = Instant::now();
    let report = plan.apply(vault)?;
    println!(
        "rename           plan {planned:.1?}, apply {:.1?} for {notes} notes, {} failed",
        started.elapsed(),
        report.failed.len()
    );
    Ok(())
}

fn report(name: &str, mut runs: Vec<Duration>) {
    runs.sort_unstable();
    println!(
        "{name:<16} median {:>9.1?}  range {:.1?} to {:.1?}  ({} runs)",
        runs[runs.len() / 2],
        runs[0],
        runs[runs.len() - 1],
        runs.len()
    );
}
