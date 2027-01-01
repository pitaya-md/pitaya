//! `cargo bench -p graph -- [notes] [links]` measures the graph of a generated vault, which has 50,000
//! notes unless another number is given. Without a second number notes have few links, and with one
//! each has between half of it and all of it.

use std::{
    error::Error,
    fmt::Write as _,
    fs,
    hint::black_box,
    time::{Duration, Instant},
};

use graph::{Filters, Forces, Graph, Layout, Timeline};
use notes_index::Index;
use search::{CancelToken, Document, Filter};
use vault::{Vault, VaultPath};

const NOTES: usize = 50_000;
const NOTES_PER_FOLDER: usize = 100;
const RUNS: usize = 9;
const FILTERS: [&str; 10] = [
    "sentence",
    "\"links to\" -path:3",
    "tag:area/7 OR [status:done]",
    "path:\"Project 1\" -(tag:topic3 file:4)",
    "-a",
    "line:(links sentence)",
    "section:sentence",
    "task:\"\"",
    "/\\d{3}\\]\\]/",
    "path:\"Project 1/\" /links/",
];

fn main() -> Result<(), Box<dyn Error>> {
    let mut numbers = std::env::args().filter_map(|text| text.parse().ok());
    let count = numbers.next().unwrap_or(NOTES);
    let most_links = numbers.next();
    let folder = tempfile::tempdir()?;
    let mut documents = Vec::new();
    for index in 0..count {
        let path = format!("Project {}/Note {index}.md", index / NOTES_PER_FOLDER);
        let location = folder.path().join(&path);
        if index % NOTES_PER_FOLDER == 0
            && let Some(parent) = location.parent()
        {
            fs::create_dir_all(parent)?;
        }
        let text = note(index, count, most_links)?;
        fs::write(&location, &text)?;
        documents.push(Document {
            id: path.clone(),
            title: format!("Note {index}"),
            path,
            body: text,
            tags: Vec::new(),
            properties: Vec::new(),
            modified: std::time::UNIX_EPOCH,
        });
    }
    let (vault, _events) = Vault::open(folder.path())?;
    let files = vault.snapshot();
    let mut index = Index::open(vault.clone(), &files)?;
    while index.read_batch() {}
    let notes = index.snapshot();
    let mut words = search::Index::new();
    words.insert(documents);
    let words = words.snapshot();

    let all = Graph::read(files.entries(), &notes).with_missing(&notes);
    report("read the graph", || {
        Graph::read(files.entries(), &notes).with_missing(&notes)
    });
    let read = |path: &str| {
        let path = VaultPath::parse(path).ok()?;
        Some(vault.read(&path).ok()?.text)
    };
    for raw in FILTERS {
        let filter = Filter::parse(raw)?;
        let filtered = || -> Result<_, Box<dyn Error>> {
            let filters = Filters {
                search: Some(filter.prepare(&words, &[], read, &CancelToken::new())?),
                tags: true,
                ..Filters::default()
            };
            Ok(all.filtered(&filters, &notes))
        };
        let left = filtered()?.nodes().len();
        report(&format!("{raw} leaves {left}"), filtered);
    }

    let shown = all.filtered(&Filters::default(), &notes);
    let (nodes, links) = (shown.nodes().len(), shown.links().len());
    println!("{nodes} nodes and {links} links show");
    report("begin a layout", || {
        Layout::new(&shown, Forces::default(), |_| None)
    });
    report("read the order of the files", || {
        Timeline::new(shown.clone())
    });
    let timeline = Timeline::new(shown.clone());
    report("half of the files and their layout", || {
        let half = timeline.first(timeline.files() / 2);
        Layout::new(&half, Forces::default(), |_| None)
    });
    let mut layout = Layout::new(&shown, Forces::default(), |_| None);
    report("one step at the start", || layout.step());
    let start = Instant::now();
    let mut steps = 0;
    while !layout.is_settled() {
        layout.step();
        steps += 1;
    }
    let took = start.elapsed();
    println!("{steps} steps until it is settled    {took:.1?}");
    layout.warm(0.01);
    report("one step at the end", || layout.step());
    Ok(())
}

/// Most notes link to one or two near ones, and one in ten to a few that everybody links to.
fn note(index: usize, count: usize, most_links: Option<usize>) -> Result<String, std::fmt::Error> {
    let mut text = format!(
        "---\nstatus: {}\ntags: [area/{}]\n---\n# Note {index}\n\nA sentence with words.\n",
        if index.is_multiple_of(3) {
            "done"
        } else {
            "open"
        },
        index % 50
    );
    let links = match most_links {
        Some(most) => most / 2 + index % (most - most / 2 + 1),
        None => index % 3,
    };
    for turn in 1..=links {
        let near = (index + turn * turn * 7) % count;
        writeln!(
            text,
            "It links to [[Note {near}]] here. #topic{}",
            near % 40
        )?;
    }
    if index.is_multiple_of(10) {
        writeln!(text, "Part of [[Note {}]].", index * 31 % 97 % count)?;
    }
    if index.is_multiple_of(100) {
        writeln!(text, "Some day [[Idea {}]].", index % 1_000)?;
    }
    Ok(text)
}

fn report<T>(name: &str, mut work: impl FnMut() -> T) {
    let mut times: Vec<Duration> = (0..RUNS)
        .map(|_| {
            let start = Instant::now();
            black_box(work());
            start.elapsed()
        })
        .collect();
    times.sort_unstable();
    let (median, most) = (times[RUNS / 2], times[RUNS - 1]);
    println!("{name:55} p50 {median:>9.2?}  max {most:>9.2?}");
}
