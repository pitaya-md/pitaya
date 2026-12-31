use std::collections::HashSet;

const COMMON: &str = "the of and to in a is that for it as was with be by on not he i this are or \
his from at which but have an had they you were their one all we can her has there been if more \
when will would who so no de que o e do da em um para com não uma os no se na por mais as dos \
como mas foi ao ele das tem à seu sua ou ser quando muito há nos já está eu também só pelo pela \
about up out them then she many some these two may other into its time could only new project \
note meeting idea work plan people week day year first after also like need make good review";

const ONSETS: &[&str] = &[
    "s", "s", "s", "c", "c", "c", "p", "p", "p", "d", "d", "r", "r", "m", "m", "t", "t", "b", "b",
    "f", "f", "h", "l", "l", "g", "n", "v", "w", "j", "k", "st", "pr", "tr", "ch", "sh", "br",
    "con", "re", "in", "un", "de", "ex", "a", "e", "i", "o",
];
const VOWELS: &[&str] = &[
    "a", "a", "e", "e", "e", "i", "i", "o", "o", "u", "ea", "ou", "io", "ai",
];
const ACCENTED: &[&str] = &["ã", "é", "í", "ó", "ç", "ê"];
const CODAS: &[&str] = &[
    "", "", "", "", "n", "r", "s", "t", "l", "m", "d", "ck", "nt", "st", "ng", "rd", "ll",
];
const ENDINGS: &[&str] = &[
    "", "", "", "s", "ed", "ing", "er", "tion", "ção", "ly", "ment", "al", "mente",
];

const VOCABULARY: usize = 400_000;
const DAY: u64 = 86_400;

pub struct Random(u64);

impl Random {
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }

    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    pub fn below(&mut self, limit: usize) -> usize {
        (self.next() % limit.max(1) as u64) as usize
    }

    pub fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }

    pub fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len())]
    }
}

pub struct Note {
    pub title: String,
    pub path: String,
    pub body: String,
    pub tags: Vec<String>,
    pub aliases: Vec<String>,
    pub modified: u64,
}

pub struct Corpus {
    words: Vec<String>,
    cumulative: Vec<f64>,
    tags: Vec<String>,
    folders: Vec<String>,
}

impl Corpus {
    pub fn new(seed: u64) -> Self {
        let mut random = Random::new(seed);
        let mut seen = HashSet::new();
        let mut words = Vec::with_capacity(VOCABULARY);
        for word in COMMON.split_whitespace() {
            if seen.insert(word.to_owned()) {
                words.push(word.to_owned());
            }
        }
        while words.len() < VOCABULARY {
            let syllables = 1
                + usize::from(words.len() > 1_500 || random.unit() < 0.5)
                + usize::from(words.len() > 40_000 || random.unit() < 0.2);
            let mut word = String::new();
            for _ in 0..syllables {
                word.push_str(random.pick(ONSETS));
                let vowels = if random.unit() < 0.03 {
                    ACCENTED
                } else {
                    VOWELS
                };
                word.push_str(random.pick(vowels));
                word.push_str(random.pick(CODAS));
            }
            word.push_str(random.pick(ENDINGS));
            if seen.insert(word.clone()) {
                words.push(word);
            }
        }
        let mut total = 0.0;
        let cumulative = (0..words.len())
            .map(|rank| {
                total += 1.0 / (rank as f64 + 2.7).powf(1.07);
                total
            })
            .collect();
        let tags = (0..500)
            .map(|index| words[300 + index * 7].clone())
            .collect();
        let folders = (0..400)
            .map(|index| {
                let depth = 1 + index % 3;
                (0..depth)
                    .map(|level| words[400 + (index / 3usize.pow(level as u32)) * 5].clone())
                    .collect::<Vec<_>>()
                    .join("/")
            })
            .collect();
        Self {
            words,
            cumulative,
            tags,
            folders,
        }
    }

    pub fn word(&self, random: &mut Random) -> &str {
        let total = self.cumulative[self.cumulative.len() - 1];
        let target = random.unit() * total;
        let rank = self.cumulative.partition_point(|value| *value < target);
        &self.words[rank.min(self.words.len() - 1)]
    }

    pub fn topic_word(&self, random: &mut Random) -> &str {
        &self.words[(100.0 * (300f64).powf(random.unit())) as usize]
    }

    pub fn notes(&self, count: usize, seed: u64) -> Vec<Note> {
        (0..count)
            .map(|index| self.note(index, &mut Random::new(seed ^ ((index as u64) << 20))))
            .collect()
    }

    pub fn note(&self, index: usize, random: &mut Random) -> Note {
        let title_length = 1 + random.below(4);
        let mut title = (0..title_length)
            .map(|_| self.topic_word(random))
            .collect::<Vec<_>>()
            .join(" ");
        if random.unit() < 0.2 {
            title = format!("2026-{:02}-{:02} {title}", 1 + index % 12, 1 + index % 28);
        }
        let folder = &self.folders[(400.0 * random.unit().powi(2)) as usize];
        let normal = (-2.0 * random.unit().max(1e-12).ln()).sqrt()
            * (std::f64::consts::TAU * random.unit()).cos();
        let length = (220.0 * (0.9 * normal).exp()).clamp(3.0, 20_000.0) as usize;
        let tag_count = random.below(4);
        Note {
            path: format!("{folder}/{title} {index}.md"),
            body: self.body(length, random),
            tags: (0..tag_count)
                .map(|_| self.tags[(500.0 * random.unit().powi(3)) as usize].clone())
                .collect(),
            aliases: if random.unit() < 0.05 {
                vec![format!(
                    "{} {}",
                    self.topic_word(random),
                    self.topic_word(random)
                )]
            } else {
                Vec::new()
            },
            modified: 1_700_000_000 + random.below(900) as u64 * DAY,
            title,
        }
    }

    fn body(&self, length: usize, random: &mut Random) -> String {
        let mut body = String::with_capacity(length * 7);
        let mut used: Vec<&str> = Vec::with_capacity(length);
        let mut paragraph = 0;
        while used.len() < length {
            if paragraph == 0 {
                paragraph = 10 + random.below(60);
                let prefix = *random.pick(&["\n\n", "\n\n", "\n- ", "\n- [ ] ", "\n\n## ", "\n> "]);
                body.push_str(prefix.trim_start_matches(if body.is_empty() { "\n" } else { "" }));
            }
            let word = if !used.is_empty() && random.unit() < 0.15 {
                used[random.below(used.len())]
            } else {
                self.word(random)
            };
            used.push(word);
            paragraph -= 1;
            match random.below(100) {
                0 => body.extend(["**", word, "** "]),
                1 => body.extend(["[[", word, "]] "]),
                2 => body.extend(["[", word, "](https://example.com/", word, ") "]),
                3 => body.extend(["`", word, "` "]),
                4..=9 => body.extend([word, ". "]),
                10..=15 => body.extend([word, ", "]),
                _ => body.extend([word, " "]),
            }
        }
        body
    }

    pub fn typed_queries(&self, notes: &[Note], count: usize, seed: u64) -> Vec<String> {
        let mut random = Random::new(seed);
        (0..count)
            .flat_map(|_| {
                let note = random.pick(notes);
                let words: Vec<&str> = note
                    .body
                    .split(|c: char| !c.is_alphanumeric())
                    .filter(|word| !word.is_empty())
                    .collect();
                let length = 1 + random.below(4);
                let start = random.below(words.len().saturating_sub(length).max(1));
                let mut phrase = words[start..(start + length).min(words.len())].join(" ");
                if random.unit() < 0.2 {
                    phrase = with_typo(&phrase, &mut random);
                }
                keystrokes(&phrase)
            })
            .collect()
    }
}

pub fn with_typo(text: &str, random: &mut Random) -> String {
    let mut characters: Vec<char> = text.chars().collect();
    let position = random.below(characters.len());
    match random.below(3) {
        0 => {
            characters.remove(position);
        }
        1 => characters.insert(position, 'e'),
        _ => {
            let next = (position + 1).min(characters.len() - 1);
            characters.swap(position, next);
        }
    }
    characters.into_iter().collect()
}

pub fn keystrokes(text: &str) -> Vec<String> {
    text.char_indices()
        .map(|(start, character)| text[..start + character.len_utf8()].to_owned())
        .filter(|typed| !typed.ends_with(' '))
        .collect()
}
