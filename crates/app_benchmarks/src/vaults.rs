use std::{
    fmt::{self, Write as _},
    fs,
    path::Path,
};

use anyhow::ensure;
use pitaya::measure::Plan;

const VOCABULARY: usize = 20_000;
const NOTES_PER_FOLDER: usize = 100;
const NOTES_TO_OPEN: usize = 20;
const SYLLABLES: [&str; 24] = [
    "ba", "ca", "con", "da", "de", "dor", "fa", "gra", "in", "la", "lo", "ma", "men", "mi", "na",
    "no", "per", "pro", "ra", "re", "si", "ta", "tra", "vi",
];

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum VaultKind {
    /// Somebody who just began.
    Small,
    /// The size that Pitaya is made for.
    Large,
    /// Few notes, each as long as a book.
    Long,
}

#[derive(Clone, Copy)]
pub struct VaultSize {
    pub notes: usize,
    pub bytes: usize,
}

impl VaultKind {
    pub const ALL: [Self; 3] = [Self::Small, Self::Large, Self::Long];

    pub fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.to_string() == name)
    }

    fn notes(self) -> usize {
        match self {
            Self::Small => 200,
            Self::Large => 50_000,
            Self::Long => 40,
        }
    }

    fn note_length(self) -> usize {
        match self {
            Self::Small | Self::Large => 1_500,
            Self::Long => 500_000,
        }
    }
}

impl fmt::Display for VaultKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Small => "small",
            Self::Large => "large",
            Self::Long => "long",
        })
    }
}

/// SplitMix64. The same seed gives the same vault on every computer.
struct Random(u64);

impl Random {
    fn below(&mut self, limit: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((mixed ^ (mixed >> 31)) % limit as u64) as usize
    }
}

/// The words from the most common to the rarest. Their number is written in syllables.
fn word(rank: usize) -> String {
    let mut word = String::new();
    let mut rest = rank + SYLLABLES.len();
    while rest > 0 {
        word.push_str(SYLLABLES[rest % SYLLABLES.len()]);
        rest /= SYLLABLES.len();
    }
    word
}

fn sentence(random: &mut Random) -> String {
    let words = 6 + random.below(12);
    let words: Vec<_> = (0..words)
        .map(|_| {
            // Few words are common and most are rare, as in real text.
            let limit = random.below(VOCABULARY) + 1;
            word(random.below(limit) * random.below(limit) / VOCABULARY)
        })
        .collect();
    format!("{}.", words.join(" "))
}

fn note_path(index: usize) -> String {
    format!("Project {}/Note {index}.md", index / NOTES_PER_FOLDER)
}

fn note(index: usize, kind: VaultKind) -> Result<String, fmt::Error> {
    let mut random = Random(index as u64);
    // From a third to five thirds of the usual length.
    let length = kind.note_length() / 3 + random.below(kind.note_length() * 4 / 3);
    let mut text = format!(
        "---\nstatus: open\ntags: [area/{}]\n---\n# Note {index}\n",
        index % 50
    );
    let mut part = 0;
    while text.len() < length {
        part += 1;
        let other = random.below(kind.notes());
        let paragraph = [(); 3].map(|()| sentence(&mut random)).join(" ");
        match part % 6 {
            0 => write!(text, "\n## Part {part}\n\n{paragraph}\n")?,
            1 => write!(
                text,
                "\n{paragraph} See [[Note {other}]] and **{}**\n",
                sentence(&mut random)
            )?,
            2 => write!(
                text,
                "\n- [ ] {} 📅 2026-10-20\n- [x] {}\n",
                sentence(&mut random),
                sentence(&mut random)
            )?,
            3 => write!(text, "\n{paragraph} #topic{}\n", other % 40)?,
            4 => write!(text, "\n> [!note] Details\n> {}\n", sentence(&mut random))?,
            _ => write!(
                text,
                "\n| Name | Value |\n| --- | ---: |\n| {} | {other} |\n",
                word(other)
            )?,
        }
    }
    Ok(text)
}

pub fn generate(kind: VaultKind, root: &Path) -> anyhow::Result<VaultSize> {
    ensure!(!root.exists(), "{} exists already", root.display());
    let mut bytes = 0;
    for index in 0..kind.notes() {
        let location = root.join(note_path(index));
        if index % NOTES_PER_FOLDER == 0
            && let Some(folder) = location.parent()
        {
            fs::create_dir_all(folder)?;
        }
        let text = note(index, kind)?;
        bytes += text.len();
        fs::write(location, text)?;
    }
    Ok(VaultSize {
        notes: kind.notes(),
        bytes,
    })
}

/// Looks for common and rare words, two words, and the start of a word. Every vault has them all.
pub fn plan() -> Plan {
    Plan {
        notes: (0..NOTES_TO_OPEN).map(note_path).collect(),
        queries: vec![
            word(3),
            word(40),
            word(400),
            word(2_000),
            format!("{} {}", word(5), word(60)),
            word(100).chars().take(4).collect(),
        ],
    }
}
