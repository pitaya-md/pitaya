//! Times a full parse and one-character edits on 1 MB notes.
//!
//! `cargo bench -p markdown`

use std::{
    fmt::Write,
    hint::black_box,
    time::{Duration, Instant},
};

use markdown::{Document, Edit};

const NOTE_LEN: usize = 1_000_000;
const PARSE_RUNS: usize = 30;
const EDIT_RUNS: usize = 2_000;

/// Prose, lists, tasks, tables, code and callouts in the proportions of a long journal.
fn journal() -> String {
    let mut note = "---\ntitle: Journal\ntags: [journal, bench]\n---\n".to_owned();
    let mut day = 0;
    while note.len() < NOTE_LEN {
        day += 1;
        write!(
            note,
            "## Day {day}\n\n\
             Met [[People/Ana|Ana]] about the **launch plan** and the *open questions* from \
             [the review](https://example.com/{day}). See `cargo bench` and #work/launch.\n\
             The second line keeps going with ==a highlight==, some $x^2 + y^2$ math and a \
             plain sentence that has no markup at all, because most sentences have none.\n\n\
             - [ ] Send notes to Ana 📅 2026-10-20 #followup\n\
             - [x] Book the room ✅ 2026-10-01\n    - nested item with [[Room {day}]]\n\n\
             > [!note]- Details\n> A callout with **bold** text\n> and a second line ^d{day}\n\n\
             | Name | Value |\n| --- | ---: |\n| alpha | {day} |\n| beta | [[B|b]] |\n\n\
             ```rust\nfn day() -> u32 {{\n    {day}\n}}\n```\n\n"
        )
        .expect("writing to a string");
    }
    note
}

/// One list that covers the whole note, the worst case for an edit.
fn single_list() -> String {
    let mut note = String::new();
    while note.len() < NOTE_LEN {
        note.push_str("- [ ] A task with **bold** text, a [[Link]] and a #tag\n");
    }
    note
}

fn median(mut times: Vec<Duration>) -> (Duration, Duration, Duration) {
    times.sort_unstable();
    (times[0], times[times.len() / 2], times[times.len() - 1])
}

fn report(name: &str, times: Vec<Duration>) {
    let runs = times.len();
    let (fastest, median, slowest) = median(times);
    println!("{name:<34} median {median:>10.2?}  range {fastest:.2?} to {slowest:.2?}  n={runs}");
}

fn time_parse(name: &str, note: &str) {
    let times = (0..PARSE_RUNS)
        .map(|_| {
            let started = Instant::now();
            let document = Document::parse(black_box(note)).expect("the note fits");
            let elapsed = started.elapsed();
            black_box(document);
            elapsed
        })
        .collect();
    report(name, times);
}

/// Types and deletes one letter at places spread over the note.
fn time_edits(name: &str, note: &str, runs: usize) {
    let mut document = Document::parse(note).expect("the note fits");
    let mut source = note.to_owned();
    let mut times = Vec::with_capacity(runs);
    let mut reparsed = 0;
    for run in 0..runs / 2 {
        let target = note.len() / 10 + (note.len() * 8 / 10) * (run * 7919 % runs) / runs;
        let target = source.floor_char_boundary(target);
        let at = target + source[target..].find("text").expect("the note has text") + 2;
        for (removed, inserted) in [(0, "x"), (1, "")] {
            source.replace_range(at..at + removed, inserted);
            let edit = Edit {
                range: at..at + removed,
                inserted: inserted.len(),
            };
            let started = Instant::now();
            let changes = document.edit(black_box(&source), &edit);
            times.push(started.elapsed());
            reparsed += changes.expect("the edit matches").edited.len();
        }
    }
    assert_eq!(document, Document::parse(&source).expect("the note fits"));
    println!(
        "{:<34} {} bytes parsed per edit",
        "",
        reparsed / times.len()
    );
    report(name, times);
}

fn main() {
    let journal = journal();
    let list = single_list();
    let document = Document::parse(&journal).expect("the note fits");
    println!(
        "journal: {} bytes, {} pieces, {} links, {} tags, {} tasks",
        journal.len(),
        document.pieces_in(0..journal.len()).count(),
        document.links().count(),
        document.tags().count(),
        document.tasks().count(),
    );
    time_parse("full parse, journal", &journal);
    time_parse("full parse, one list", &list);
    time_edits("one-character edit, journal", &journal, EDIT_RUNS);
    time_edits("one-character edit, one list", &list, PARSE_RUNS * 2);
}
