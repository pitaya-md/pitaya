use std::{collections::BTreeSet, sync::LazyLock};

use rustc_hash::FxHashSet;

static FILLER: LazyLock<FxHashSet<&str>> =
    LazyLock::new(|| FILLER_WORDS.split_ascii_whitespace().collect());

/// Words of English and Portuguese that say nothing about the subject, without accents.
const FILLER_WORDS: &str = "a about after all already also always am an and any are as at be been before \
being both but by can could did do does each every for from had has have he her here him his how i \
if in into is it its just may me more most must my now of off on one only or other our out over she \
should so some such than that the their them then there these they this those to too under until \
up us use used uses using very was we were what when where which while who why will with would you \
your ainda ao aos apenas aqui as assim ate cada com como cujo da das de dela dele deles depois \
desde deve devem do dos e ela elas ele eles em entao entre era essa essas esse esses esta estao \
estas estava este estes estou eu foi foram fosse ha isso isto ja la lhe mais mas me mesma mesmo \
meu minha muito na nas no nos nossa nosso num numa o onde os ou para pela pelas pelo pelos pode \
podem por porque pra qual quando que quem se seja sempre ser seu seus sao sob sobre sua suas \
tambem tao tem tempo ter todo todos tudo um uma umas uns usa usado usam usamos usando usar uso voce \
voces vai";

/// These change what a sentence says, so two texts that differ in them never count as the same.
const NEGATIONS: &[&str] = &[
    "avoid", "cannot", "evitar", "except", "exceto", "instead", "jamais", "nao", "neither",
    "never", "nor", "not", "nunca", "sem", "stop", "without",
];

/// Longest first, in the order in which they are tried.
const ENDINGS: &[&str] = &[
    "izations", "amentos", "imentos", "ization", "adores", "amento", "ancias", "ations", "encias",
    "imento", "itions", "acoes", "adora", "ances", "ancia", "ation", "aveis", "ement", "ences",
    "encia", "icoes", "ition", "iveis", "izada", "izado", "izing", "mente", "ments", "able",
    "acao", "adas", "ador", "ados", "ance", "ando", "aram", "ated", "ates", "ator", "avel", "edor",
    "ence", "endo", "eram", "ible", "icao", "idas", "idor", "idos", "indo", "ings", "iram", "ivel",
    "izar", "ized", "izes", "ment", "sion", "ada", "ado", "ate", "ers", "ida", "ido", "ies", "ing",
    "ion", "iza", "ize", "oes", "ors", "sao", "ar", "ed", "er", "es", "ir", "ly", "or", "ou",
];
const SHORTEST_STEM: usize = 3;
const LONGEST_STEM: usize = 8;

/// The words of a text in a form in which `editors`, `editing` and `Editor` are equal, and many
/// Portuguese words equal their English relatives. In the order of the text, repeats included.
pub(super) fn terms(text: &str) -> Vec<String> {
    let mut terms = Vec::new();
    search::for_each_word(text, |word, range| {
        if FILLER.contains(word) {
            return;
        }
        terms.push(stem(word));
        let parts = name_parts(&text[range]);
        terms.extend(parts.map(|part| stem(&part.to_lowercase())));
    });
    terms
}

/// What a text says, for comparing it with another one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Gist {
    pub words: BTreeSet<String>,
    /// Numbers and negations.
    pub decisive: BTreeSet<String>,
}

impl Gist {
    pub fn new(text: &str) -> Self {
        let (decisive, words) = terms(text).into_iter().partition(|term| {
            NEGATIONS.contains(&term.as_str())
                || term.starts_with(|first: char| first.is_ascii_digit())
        });
        Self { words, decisive }
    }

    /// Whether reading `other` after this one gives next to nothing new.
    pub fn covers(&self, other: &Self) -> bool {
        let common = other.words.intersection(&self.words).count();
        self.decisive.is_superset(&other.decisive)
            && has_same_negations(self, other)
            && common * 10 >= other.words.len() * 9
    }
}

pub(super) fn has_same_negations(left: &Gist, right: &Gist) -> bool {
    let is_negated = |gist: &Gist| {
        NEGATIONS
            .iter()
            .any(|negation| gist.decisive.contains(*negation))
    };
    is_negated(left) == is_negated(right)
}

fn stem(word: &str) -> String {
    if !word.bytes().all(|byte| byte.is_ascii_lowercase()) || NEGATIONS.contains(&word) {
        return word.to_owned();
    }
    let mut stem = word;
    for _ in 0..2 {
        let shorter = ENDINGS.iter().find_map(|ending| {
            stem.strip_suffix(ending)
                .filter(|rest| rest.len() >= SHORTEST_STEM)
        });
        let Some(shorter) = shorter else {
            break;
        };
        stem = shorter;
    }
    if stem.len() > SHORTEST_STEM && stem.ends_with('s') && !stem.ends_with("ss") {
        stem = &stem[..stem.len() - 1];
    }
    if stem.len() > SHORTEST_STEM {
        stem = stem.trim_end_matches(['a', 'e', 'i', 'o', 'y']);
    }
    let stem = if stem.len() < SHORTEST_STEM {
        word
    } else {
        stem
    };
    stem[..stem.len().min(LONGEST_STEM)].to_owned()
}

/// `NSTextView` gives `NS`, `Text` and `View`. A plain word gives nothing.
fn name_parts(word: &str) -> impl Iterator<Item = &str> {
    let bytes = word.as_bytes();
    let starts_part = |index: usize| {
        let is_upper = |at: usize| bytes.get(at).is_some_and(u8::is_ascii_uppercase);
        let is_lower = |at: usize| bytes.get(at).is_some_and(u8::is_ascii_lowercase);
        is_upper(index) && (is_lower(index - 1) || (is_upper(index - 1) && is_lower(index + 1)))
    };
    let mut cuts: Vec<usize> = (1..bytes.len())
        .filter(|index| starts_part(*index))
        .collect();
    if !cuts.is_empty() {
        cuts.insert(0, 0);
        cuts.push(word.len());
    }
    (1..cuts.len()).filter_map(move |index| word.get(cuts[index - 1]..cuts[index]))
}
