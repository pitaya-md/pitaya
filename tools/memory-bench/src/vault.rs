use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use serde::Deserialize;

use crate::random::Random;

#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub path: String,
    pub source: String,
}

/// The hand-written notes are in every vault. Only the invented ones around them grow.
pub struct Corpus {
    written: BTreeMap<String, String>,
    inventions: Inventions,
    seed: u64,
}

#[derive(Deserialize)]
struct Inventions {
    projects: Vec<String>,
    services: Vec<String>,
    tools: Vec<String>,
    days: Languages<String>,
    memories: Languages<MemoryTemplate>,
    headings: Languages<String>,
    note_titles: Languages<String>,
    filler: Languages<String>,
}

#[derive(Deserialize)]
struct MemoryTemplate {
    kind: String,
    title: String,
    /// Two ways to say the same.
    bodies: [String; 2],
}

#[derive(Deserialize)]
struct Languages<T> {
    en: Vec<T>,
    pt: Vec<T>,
}

#[derive(Clone, Copy)]
enum Language {
    English,
    Portuguese,
}

impl<T> Languages<T> {
    fn get(&self, language: Language) -> &[T] {
        match language {
            Language::English => &self.en,
            Language::Portuguese => &self.pt,
        }
    }
}

fn folder() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("corpus")
}

fn read(path: &Path) -> Result<String> {
    fs::read_to_string(path).with_context(|| format!("cannot read {}", path.display()))
}

pub fn read_json<T: for<'a> Deserialize<'a>>(name: &str) -> Result<T> {
    let path = folder().join(name);
    serde_json::from_str(&read(&path)?).with_context(|| format!("cannot parse {}", path.display()))
}

fn collect(folder: &Path, prefix: &str, notes: &mut BTreeMap<String, String>) -> Result<()> {
    let entries =
        fs::read_dir(folder).with_context(|| format!("cannot list {}", folder.display()))?;
    for entry in entries {
        let path = entry?.path();
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        let name = format!("{prefix}{name}");
        if path.is_dir() {
            collect(&path, &format!("{name}/"), notes)?;
        } else if name.ends_with(".md") {
            notes.insert(name, read(&path)?);
        }
    }
    Ok(())
}

impl Corpus {
    pub fn load(seed: u64) -> Result<Self> {
        let inventions: Inventions = read_json("distractors.json")?;
        let mut written = BTreeMap::new();
        collect(&folder().join("vault"), "", &mut written)?;
        for (path, source) in &mut written {
            *source = inventions.lengthen(source, &mut Random::for_name(seed, path));
        }
        Ok(Self {
            written,
            inventions,
            seed,
        })
    }

    /// Only for hand-written notes.
    pub fn source(&self, path: &str) -> Option<&str> {
        self.written.get(path).map(String::as_str)
    }

    pub fn vault(&self, size: usize) -> Vec<Note> {
        let mut random = Random::new(self.seed);
        let mut notes = self.written.clone();
        while notes.len() < size {
            for note in self.inventions.invent(&mut random) {
                if notes.len() < size {
                    notes.entry(note.path).or_insert(note.source);
                }
            }
        }
        notes
            .into_iter()
            .map(|(path, source)| Note { path, source })
            .collect()
    }
}

/// The values for the names in braces of a template.
struct Slots(Vec<(&'static str, String)>);

impl Slots {
    fn fill(&self, template: &str) -> String {
        self.0
            .iter()
            .fold(template.to_owned(), |text, (name, value)| {
                text.replace(name, value)
            })
    }
}

impl Inventions {
    fn slots(&self, language: Language, random: &mut Random) -> Slots {
        Slots(vec![
            ("{project}", random.pick(&self.projects).clone()),
            ("{service}", random.pick(&self.services).clone()),
            ("{tool}", random.pick(&self.tools).clone()),
            ("{day}", random.pick(self.days.get(language)).clone()),
            ("{n}", (100 + random.below(8_900)).to_string()),
            ("{d}", (5 + random.below(85)).to_string()),
            ("{m}", (2 + random.below(9)).to_string()),
            ("{k}", (1 + random.below(400)).to_string()),
        ])
    }

    /// Replaces each `<!-- filler en 4 -->` line by that many invented sections.
    fn lengthen(&self, source: &str, random: &mut Random) -> String {
        let mut text = String::with_capacity(source.len());
        for line in source.split_inclusive('\n') {
            let words: Vec<&str> = line.split_whitespace().collect();
            let filler = match words[..] {
                ["<!--", "filler", "en", count, "-->"] => Some((Language::English, count)),
                ["<!--", "filler", "pt", count, "-->"] => Some((Language::Portuguese, count)),
                _ => None,
            };
            if let Some((language, count)) = filler
                && let Ok(count) = count.parse()
            {
                text.push_str(&self.sections(language, count, random));
                text.push('\n');
            } else {
                text.push_str(line);
            }
        }
        text
    }

    fn sections(&self, language: Language, count: usize, random: &mut Random) -> String {
        let mut blocks = Vec::new();
        for _ in 0..count {
            blocks.push(format!("## {}", random.pick(self.headings.get(language))));
            for _ in 0..1 + random.below(3) {
                let sentences: Vec<String> = (0..2 + random.below(3))
                    .map(|_| {
                        let sentence = random.pick(self.filler.get(language));
                        self.slots(language, random).fill(sentence)
                    })
                    .collect();
                blocks.push(sentences.join(" "));
            }
        }
        blocks.join("\n\n")
    }

    fn invent(&self, random: &mut Random) -> Vec<Note> {
        let language = *random.pick(&[Language::English, Language::Portuguese]);
        if random.chance(50) {
            self.invent_memories(language, random)
        } else {
            vec![self.invent_note(language, random)]
        }
    }

    fn invent_note(&self, language: Language, random: &mut Random) -> Note {
        let title = random.pick(self.note_titles.get(language));
        let title = self.slots(language, random).fill(title);
        let is_long = random.chance(10);
        let count = if is_long {
            15 + random.below(25)
        } else {
            1 + random.below(6)
        };
        let sections = self.sections(language, count, random);
        Note {
            path: format!("Notes/Work/{title}.md"),
            source: format!("# {title}\n\n{sections}\n"),
        }
    }

    /// One memory, sometimes with the one it replaced or with another that says the same.
    fn invent_memories(&self, language: Language, random: &mut Random) -> Vec<Note> {
        let template = random.pick(self.memories.get(language));
        let slots = self.slots(language, random);
        let mut old_slots = self.slots(language, random);
        old_slots.0[..2].clone_from_slice(&slots.0[..2]);
        let company = random.below(100);
        let title = slots.fill(&template.title);
        let [body, same_body] = [0, 1].map(|index| slots.fill(&template.bodies[index]));
        let mut write = |status: &str, supersedes: &str, title: &str, body: &str| {
            let properties = format!("memory: {}\nstatus: {status}\n{supersedes}", template.kind);
            memory(&properties, title, body, random)
        };
        match company {
            0..20 => {
                let old_title = format!("{title} (2025)");
                let old_body = old_slots.fill(&template.bodies[0]);
                let supersedes = format!("supersedes:\n  - \"[[{old_title}]]\"\n");
                vec![
                    write("superseded", "", &old_title, &old_body),
                    write("active", &supersedes, &title, &body),
                ]
            }
            20..35 => vec![
                write("active", "", &format!("{title}, note"), &same_body),
                write("active", "", &title, &body),
            ],
            _ => vec![write("active", "", &title, &body)],
        }
    }
}

fn memory(properties: &str, title: &str, body: &str, random: &mut Random) -> Note {
    let bits = random.next();
    let (first, second, third) = (bits & 0xffff, bits >> 16 & 0xfff, bits >> 28 & 0xfff);
    let last = random.next() & 0xffff_ffff_ffff;
    let (month, day) = (1 + random.below(11), 1 + random.below(28));
    Note {
        path: format!("Memory/{title}.md"),
        source: format!(
            "---\nid: 0198f1c2-{first:04x}-7{second:03x}-9{third:03x}-{last:012x}\n{properties}\
             agent: claude-code\ncreated: 2026-{month:02}-{day:02}T10:00:00Z\nreviewed: false\n\
             ---\n\n# {title}\n\n{body}\n"
        ),
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;
    use crate::SEED;

    #[test]
    fn a_seed_gives_one_vault_and_sizes_only_add_notes() {
        let corpus = Corpus::load(SEED).unwrap();
        let small = corpus.vault(100);
        assert_eq!(small, Corpus::load(SEED).unwrap().vault(100));
        assert!(small != Corpus::load(SEED + 1).unwrap().vault(100));
        let large = corpus.vault(600);
        assert_eq!((small.len(), large.len()), (100, 600));
        assert!(small.iter().all(|note| large.contains(note)));
    }
}
