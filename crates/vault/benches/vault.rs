//! Measures a vault of 50,000 notes. Without arguments it generates and measures a nested and a
//! flat vault in a temporary folder. `generate <folder> <nested|flat>` and `open <folder>` run
//! the steps apart, so that the volume can be remounted in between for a cold measurement.

use std::{
    env,
    error::Error,
    fmt::Write as _,
    fs,
    hint::black_box,
    path::Path,
    time::{Duration, Instant},
};

use vault::{Vault, VaultPath};

const NOTES: usize = 50_000;
const NOTES_PER_FOLDER: usize = 100;
const FOLDERS_PER_AREA: usize = 25;
const OPEN_RUNS: usize = 15;
const EDIT_RUNS: usize = 101;

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

fn main() -> Outcome {
    let arguments: Vec<String> = env::args()
        .skip(1)
        .filter(|argument| argument != "--bench")
        .collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    match arguments[..] {
        ["generate", folder, layout] => generate(Path::new(folder), layout == "flat"),
        ["open", folder] => {
            let started = Instant::now();
            let (vault, _events) = Vault::open(folder)?;
            let elapsed = started.elapsed();
            println!("open once      {elapsed:>10.1?}  {} notes", notes(&vault));
            Ok(())
        }
        _ => {
            for layout in ["nested", "flat"] {
                let folder = tempfile::tempdir()?;
                generate(folder.path(), layout == "flat")?;
                println!("{layout}");
                measure(folder.path())?;
            }
            Ok(())
        }
    }
}

fn note_path(index: usize, is_flat: bool) -> String {
    if is_flat {
        return format!("Note {index}.md");
    }
    let folder = index / NOTES_PER_FOLDER;
    let area = folder / FOLDERS_PER_AREA;
    format!("Area {area}/Project {folder}/Note {index}.md")
}

fn generate(root: &Path, is_flat: bool) -> Outcome {
    let mut text = String::new();
    for index in 0..NOTES {
        let location = root.join(note_path(index, is_flat));
        if let Some(folder) = location.parent() {
            fs::create_dir_all(folder)?;
        }
        text.clear();
        writeln!(text, "---\ntags: [project]\n---\n# Note {index}\n")?;
        for line in 0..index % 40 {
            writeln!(text, "Line {line} links to [[Note {}]].", index * 7 % NOTES)?;
        }
        fs::write(location, &text)?;
    }
    Ok(())
}

fn notes(vault: &Vault) -> usize {
    let snapshot = vault.snapshot();
    snapshot
        .entries()
        .filter(|entry| !entry.is_folder())
        .count()
}

fn measure(root: &Path) -> Outcome {
    let mut opens = Vec::new();
    for _ in 0..OPEN_RUNS {
        let started = Instant::now();
        let opened = Vault::open(root)?;
        opens.push(started.elapsed());
        assert_eq!(notes(&opened.0), NOTES);
    }
    report("open, warm", opens);

    let (vault, _events) = Vault::open(root)?;
    let mut rescans = Vec::new();
    let mut clones = Vec::new();
    let mut lookups = Vec::new();
    let mut edits = Vec::new();
    let is_flat = !root.join("Area 0").exists();
    for index in 0..EDIT_RUNS {
        let path = VaultPath::parse(&note_path(index * 97, is_flat))?;
        let started = Instant::now();
        let snapshot = black_box(vault.snapshot());
        clones.push(started.elapsed());

        let started = Instant::now();
        let is_found = black_box(snapshot.contains(&path));
        lookups.push(started.elapsed());
        assert!(is_found);

        let note = vault.read(&path)?;
        let text = format!("{}\nedit", note.text);
        let started = Instant::now();
        vault.edit(&path, note.revision, &text)?;
        edits.push(started.elapsed());
    }
    for _ in 0..OPEN_RUNS {
        let started = Instant::now();
        vault.rescan()?;
        rescans.push(started.elapsed());
    }
    report("rescan", rescans);
    report("snapshot clone", clones);
    report("path lookup", lookups);
    report("edit, durable", edits);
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
