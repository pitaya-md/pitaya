//! `cargo bench -p search -- [notes] [fuzzy|text]`
//!
//! CPU time covers the calling thread only. It stays meaningful when other processes compete for
//! the cores, which wall time does not.

mod corpus;

use std::{
    cmp::Ordering,
    collections::{HashMap, HashSet},
    hint::black_box,
    path::Path,
    process::Command,
    sync::Arc,
    time::{Duration, Instant, UNIX_EPOCH},
};

use corpus::{Corpus, Note, Random, keystrokes};
use rustix::time::{ClockId, clock_gettime};
use search::{CancelToken, Candidate, Document, FuzzySet, Index, Query, Snapshot, TextSearch};

const RUNS: usize = 5;
const BATCH: usize = 500;
const LIMIT: usize = 100;
const WHOLE_SEARCHES: usize = 100;
/// Of the note with many parts.
const SECTIONS: usize = 2_000;
const LINES: usize = 20;

#[derive(Clone, Copy)]
struct Sample {
    wall: f64,
    cpu: f64,
}

fn thread_time() -> Duration {
    let time = clock_gettime(ClockId::ThreadCPUTime);
    Duration::new(time.tv_sec as u64, time.tv_nsec as u32)
}

fn measure<T>(work: impl FnOnce() -> T) -> (Sample, T) {
    let (wall, cpu) = (Instant::now(), thread_time());
    let output = black_box(work());
    let sample = Sample {
        wall: wall.elapsed().as_secs_f64() * 1e3,
        cpu: (thread_time() - cpu).as_secs_f64() * 1e3,
    };
    (sample, output)
}

fn describe(samples: &[Sample]) -> String {
    let line = |name: &str, value: fn(&Sample) -> f64| {
        let mut values: Vec<f64> = samples.iter().map(value).collect();
        values.sort_by(f64::total_cmp);
        let at = |quantile: f64| values[((values.len() - 1) as f64 * quantile) as usize];
        let (median, tail, highest) = (at(0.5), at(0.99), at(1.0));
        format!("{name} p50 {median:7.3} p99 {tail:7.3} max {highest:8.3} ms")
    };
    format!(
        "{:5} samples | {} | {}",
        samples.len(),
        line("wall", |sample| sample.wall),
        line("cpu", |sample| sample.cpu)
    )
}

fn document(note: &Note) -> Document {
    Document {
        id: note.path.clone(),
        title: note.title.clone(),
        path: note.path.clone(),
        body: note.body.clone(),
        tags: note.tags.clone(),
        properties: note
            .aliases
            .iter()
            .map(|alias| ("aliases".to_owned(), alias.clone()))
            .collect(),
        modified: UNIX_EPOCH + Duration::from_secs(note.modified),
    }
}

fn resident_megabytes() -> f64 {
    let process = std::process::id().to_string();
    let output = Command::new("ps")
        .args(["-o", "rss=", "-p", &process])
        .output();
    let text = output.map(|output| output.stdout).unwrap_or_default();
    let kilobytes = String::from_utf8_lossy(&text).trim().parse::<f64>();
    kilobytes.unwrap_or(f64::NAN) / 1024.0
}

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    if let [mode, path] = arguments.as_slice()
        && mode == "memory"
    {
        report_memory(Path::new(path));
        return;
    }
    let count = arguments
        .iter()
        .find_map(|argument| argument.parse().ok())
        .unwrap_or(50_000);
    let corpus = Corpus::new(1);
    let notes = corpus.notes(count, 2);
    let bytes: usize = notes.iter().map(|note| note.body.len()).sum();
    let words: usize = notes
        .iter()
        .map(|note| note.body.split_whitespace().count())
        .sum();
    let distinct: HashSet<&str> = notes
        .iter()
        .flat_map(|note| note.body.split_whitespace())
        .collect();
    println!(
        "corpus: {count} notes, {:.0} MB, {words} words, {} distinct",
        bytes as f64 / 1e6,
        distinct.len()
    );
    let skips = |part: &str| arguments.iter().any(|argument| argument == part);
    if !skips("text") {
        bench_fuzzy(&notes);
    }
    if !skips("fuzzy") {
        bench_full_text(&corpus, &notes);
    }
}

fn bench_fuzzy(notes: &[Note]) {
    let (built, set) = measure(|| {
        let paths = notes.iter().map(|note| Candidate::path(note.path.as_str()));
        paths.collect::<FuzzySet>()
    });
    println!("fuzzy set build: {:.1} ms cpu", built.cpu);
    let mut random = Random::new(9);
    let queries: Vec<String> = (0..200)
        .flat_map(|index| {
            let note = random.pick(notes);
            let path = note.path.trim_end_matches(".md");
            let letters = path.chars().filter(|letter| letter.is_alphanumeric());
            match index % 3 {
                0 => keystrokes(&letters.step_by(2).take(8).collect::<String>()),
                1 => keystrokes(&path.replace('/', " ")),
                _ => keystrokes(&note.title),
            }
        })
        .collect();
    let recent: Vec<usize> = (0..20).map(|_| random.below(notes.len())).collect();
    let cancel = CancelToken::new();
    for run in 1..=RUNS {
        let mut found = 0;
        let mut slowest = (0.0, "");
        let samples: Vec<Sample> = queries
            .iter()
            .map(|query| {
                let (sample, matches) = measure(|| set.search(query, &recent, LIMIT, &cancel));
                found += matches.map_or(0, |matches| matches.len());
                if sample.wall > slowest.0 {
                    slowest = (sample.wall, query);
                }
                sample
            })
            .collect();
        println!(
            "fuzzy run {run}: {} | {found} results, slowest {:?}",
            describe(&samples),
            slowest.1
        );
    }
}

fn bench_full_text(corpus: &Corpus, notes: &[Note]) {
    let documents: Vec<Document> = notes.iter().map(document).collect();
    let mut batches = documents.into_iter();
    let mut index = Index::new();
    let (built, ()) = measure(|| {
        while batches.len() > 0 {
            index.insert(batches.by_ref().take(BATCH));
        }
    });
    println!(
        "index build: {:.0} ms wall, {:.0} ms cpu",
        built.wall, built.cpu
    );

    let folder = tempfile::tempdir().expect("a temporary folder");
    let path = folder.path().join("search-index");
    let (saved, result) = measure(|| index.snapshot().save(&path));
    result.expect("the index to save");
    let size = std::fs::metadata(&path).expect("the saved index").len();
    println!(
        "save: {:.0} ms wall, {:.0} ms cpu, {:.1} MB",
        saved.wall,
        saved.cpu,
        size as f64 / 1e6
    );
    let loads: Vec<Sample> = (0..RUNS)
        .map(|_| {
            let (sample, loaded) = measure(|| Index::load(&path));
            assert_eq!(loaded.expect("the index to load").len(), notes.len());
            sample
        })
        .collect();
    println!("load: {}", describe(&loads));
    if let Ok(executable) = std::env::current_exe() {
        let status = Command::new(executable).arg("memory").arg(&path).status();
        status.expect("the memory report to run");
    }

    let typed = corpus.typed_queries(notes, 80, 3);
    let phrases: Vec<String> = typed.iter().map(|query| format!("\"{query}")).collect();
    let filtered: Vec<String> = typed
        .iter()
        .zip(notes)
        .map(|(query, note)| {
            let folder: String = note.path.chars().take(3).collect();
            format!("{query} path:{folder}")
        })
        .collect();
    let kinds = [
        ("words", &typed),
        ("phrase", &phrases),
        ("filter", &filtered),
    ];
    let snapshot = index.snapshot();
    for (kind, queries) in kinds {
        for run in 1..=RUNS {
            println!("{kind} run {run}: {}", run_queries(&snapshot, queries));
        }
    }

    bench_whole_searches(&snapshot, notes, &typed);

    let query = Query::parse("the proj review");
    let bodies = snapshot.search(&query, LIMIT, &CancelToken::new());
    let bodies: Vec<&str> = bodies
        .iter()
        .flat_map(|results| &results.hits)
        .filter_map(|hit| notes.iter().find(|note| *note.path == *hit.note.path))
        .map(|note| note.body.as_str())
        .collect();
    let (shown, _) = measure(|| {
        let matches = bodies.iter().map(|body| query.matches(body, 3));
        matches.collect::<Vec<_>>()
    });
    println!(
        "snippets for {} notes: {:.2} ms cpu",
        bodies.len(),
        shown.cpu
    );

    let updates: Vec<Sample> = (0..2_000)
        .map(|round| {
            let mut changed = document(&notes[round * 37 % notes.len()]);
            changed.body.push_str(" freshlytyped");
            let (sample, snapshot) = measure(|| {
                index.insert([changed]);
                index.snapshot()
            });
            assert_eq!(snapshot.len(), notes.len());
            sample
        })
        .collect();
    println!("one-note update: {}", describe(&updates));
    let snapshot = index.snapshot();
    println!("words after updates: {}", run_queries(&snapshot, &typed));
}

fn run_queries(snapshot: &Snapshot, queries: &[String]) -> String {
    let cancel = CancelToken::new();
    let mut found = 0;
    let mut slowest = (0.0, "");
    let samples: Vec<Sample> = queries
        .iter()
        .map(|raw| {
            let (sample, results) = measure(|| snapshot.search(&Query::parse(raw), LIMIT, &cancel));
            found += results.map_or(0, |results| results.hits.len());
            if sample.cpu > slowest.0 {
                slowest = (sample.cpu, raw);
            }
            sample
        })
        .collect();
    format!(
        "{} | {found} results, slowest {:?}",
        describe(&samples),
        slowest.1
    )
}

/// From what was typed to the snippets of each note, as the sidebar shows them.
fn bench_whole_searches(snapshot: &Snapshot, notes: &[Note], typed: &[String]) {
    let bodies: HashMap<&str, Arc<str>> = notes
        .iter()
        .map(|note| (note.path.as_str(), Arc::from(note.body.as_str())))
        .collect();
    let cancel = CancelToken::new();
    let step = (typed.len() / WHOLE_SEARCHES).max(1);
    let plain: Vec<&String> = typed.iter().step_by(step).collect();
    for _ in 0..2 {
        let words = plain.iter().map(|raw| {
            let (sample, _) = measure(|| {
                let query = Query::parse(raw);
                let found = snapshot.search(&query, LIMIT, &cancel).unwrap_or_default();
                let found = found.hits.iter();
                let shown = found.map(|hit| query.matches(&bodies[&*hit.note.path], 3));
                shown.collect::<Vec<_>>()
            });
            sample
        });
        println!(
            "whole, query alone: {}",
            describe(&words.collect::<Vec<_>>())
        );
        let whole = plain.iter().map(|raw| search_text(raw, snapshot, &bodies));
        println!(
            "whole, text search: {}",
            describe(&whole.collect::<Vec<_>>())
        );
    }
    let word = &typed[typed.len() / 2];
    for operator in ["line:", "section:", "task:", "match-case:", "section:line:"] {
        let raw = format!("{operator}{word}");
        let samples: Vec<_> = (0..RUNS)
            .map(|_| search_text(&raw, snapshot, &bodies))
            .collect();
        println!("whole, {raw}: {}", describe(&samples));
    }
    let raw = format!("/{word}\\w+ \\w+ing/");
    let samples: Vec<_> = (0..RUNS)
        .map(|_| search_text(&raw, snapshot, &bodies))
        .collect();
    println!("whole, {raw}: {}", describe(&samples));

    let mut long = String::new();
    for section in 0..SECTIONS {
        long.push_str(&format!("# Part {section}\n"));
        (0..LINES).for_each(|line| long.push_str(&format!("- [ ] words in line {line}\n")));
    }
    let note = Note {
        title: "Long".to_owned(),
        path: "Long.md".to_owned(),
        body: long,
        tags: Vec::new(),
        aliases: Vec::new(),
        modified: 0,
    };
    let mut index = Index::new();
    index.insert([document(&note)]);
    let bodies = HashMap::from([("Long.md", Arc::from(note.body.as_str()))]);
    for raw in [
        "words",
        "section:(line:(words missing))",
        "section:(line:words)",
        "block:task:(line:/missing/)",
    ] {
        let snapshot = index.snapshot();
        let samples: Vec<_> = (0..RUNS)
            .map(|_| search_text(raw, &snapshot, &bodies))
            .collect();
        println!("one long note, {raw}: {}", describe(&samples));
    }
}

fn search_text(raw: &str, snapshot: &Snapshot, bodies: &HashMap<&str, Arc<str>>) -> Sample {
    let (sample, _) = measure(|| {
        let search = TextSearch::parse(raw).expect("the search to work");
        let found = search.run(
            snapshot,
            LIMIT,
            |path| bodies.get(path).cloned(),
            &CancelToken::new(),
            |_, _| Ordering::Equal,
        );
        let found = found.unwrap_or_default();
        let found = found.hits.iter();
        let shown = found.map(|hit| search.matches(&bodies[&*hit.note.path], 0, 3));
        shown.collect::<Vec<_>>()
    });
    sample
}

fn report_memory(path: &Path) {
    let before = resident_megabytes();
    let index = Index::load(path).expect("the index to load");
    let loaded = resident_megabytes();
    println!(
        "memory: {:.0} MB resident for {} loaded notes",
        loaded - before,
        index.len()
    );
}
