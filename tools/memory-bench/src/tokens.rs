/// Estimates tokens without a tokenizer: the ones of Claude are not public.
///
/// A word is one token for every five letters, and one more when it has an accent. Three digits are
/// one token, and so is each sign and each run of line breaks. The test holds the measured error.
pub fn count(text: &str) -> usize {
    let mut tokens = 0;
    let mut rest = text;
    while let Some(first) = rest.chars().next() {
        let class = Class::of(first);
        let end = match class {
            Class::Sign => first.len_utf8(),
            _ => rest
                .find(|character| Class::of(character) != class)
                .unwrap_or(rest.len()),
        };
        let (run, after) = rest.split_at(end);
        tokens += match class {
            Class::Letter => (run.chars().count() / 5).max(1) + usize::from(!run.is_ascii()),
            Class::Digit => run.chars().count().div_ceil(3),
            Class::Break | Class::Sign => 1,
            Class::Space => 0,
        };
        rest = after;
    }
    tokens
}

#[derive(Clone, Copy, PartialEq)]
enum Class {
    Letter,
    Digit,
    Break,
    Space,
    Sign,
}

impl Class {
    fn of(character: char) -> Self {
        match character {
            '\n' => Self::Break,
            _ if character.is_alphabetic() => Self::Letter,
            _ if character.is_numeric() => Self::Digit,
            _ if character.is_whitespace() => Self::Space,
            _ => Self::Sign,
        }
    }
}

#[cfg(test)]
mod tests {
    use serde::Deserialize;

    use super::*;

    #[derive(Deserialize)]
    struct Reference {
        text: String,
        cl100k: usize,
        o200k: usize,
    }

    #[test]
    fn stays_close_to_two_public_tokenizers() {
        let references: Vec<Reference> =
            serde_json::from_str(include_str!("../corpus/token-reference.json")).unwrap();
        let estimated: usize = references.iter().map(|item| count(&item.text)).sum();
        for reference in [
            |item: &Reference| item.cl100k,
            |item: &Reference| item.o200k,
        ] {
            let real: usize = references.iter().map(reference).sum();
            let total_error = estimated as f64 / real as f64 - 1.0;
            assert!(total_error.abs() < 0.10, "{total_error}");
            for item in &references {
                let error = count(&item.text) as f64 / reference(item) as f64 - 1.0;
                assert!(error.abs() < 0.30, "{error} in {}", item.text);
            }
        }
    }
}
