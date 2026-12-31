/// How many tokens a language model needs for the text, without its tokenizer.
///
/// Errs on the high side, so that a budget holds for every model. The costs were fitted on 6,000
/// passages in English, Portuguese and code. Against the tokenizers of GPT, Llama 3 and Claude 2 it
/// never came out below the highest of them, and typically half above it. That margin is for the
/// newer Claude models, which use about 30% more tokens and have no public tokenizer.
pub fn estimate_tokens(text: &str) -> usize {
    let mut cost = 0;
    let mut word = Word::default();
    let mut previous = '\0';
    for character in text.chars() {
        if is_latin(character) {
            if character.is_ascii_uppercase() && previous.is_ascii_lowercase() {
                cost += std::mem::take(&mut word).cost();
            }
            if previous.is_ascii_digit() {
                cost += BESIDE_DIGIT;
            }
            word.push(character);
        } else {
            cost += std::mem::take(&mut word).cost();
            cost += match character {
                '0'..='9' if is_latin(previous) => DIGIT + BESIDE_DIGIT,
                '0'..='9' => DIGIT,
                '\n' => LINE_BREAK,
                _ if character.is_whitespace() => {
                    if previous.is_whitespace() && previous != '\n' {
                        REPEATED_SPACE
                    } else {
                        0
                    }
                }
                _ if !character.is_ascii() => FOREIGN_BYTE * character.len_utf8(),
                _ if character == previous => REPEATED_SIGN,
                _ => SIGN,
            };
        }
        previous = character;
    }
    (cost + word.cost()).div_ceil(TOKEN)
}

/// Costs are in hundredths of a token.
const TOKEN: usize = 100;
const DIGIT: usize = 90;
const BESIDE_DIGIT: usize = 145;
const LINE_BREAK: usize = 175;
const REPEATED_SPACE: usize = 10;
const SIGN: usize = 105;
const REPEATED_SIGN: usize = 45;
const FOREIGN_BYTE: usize = 80;
const ACCENT: usize = 100;
const ROMANCE_ENDING: usize = 160;
const LETTER_AFTER_TEN: usize = 20;
const LETTER_IN_CLUSTER: usize = 60;

fn is_latin(character: char) -> bool {
    character.is_ascii_alphabetic() || matches!(character, '\u{c0}'..='\u{24f}')
}

#[derive(Default)]
struct Word {
    letters: usize,
    accents: usize,
    consonants_in_a_row: usize,
    clustered: usize,
    last: [char; 2],
}

impl Word {
    fn push(&mut self, character: char) {
        let letter = character.to_ascii_lowercase();
        self.letters += 1;
        self.accents += usize::from(!letter.is_ascii());
        if matches!(letter, 'a' | 'e' | 'i' | 'o' | 'u' | 'y' | 'à'..='ü') {
            self.consonants_in_a_row = 0;
        } else {
            self.consonants_in_a_row += 1;
            self.clustered += usize::from(self.consonants_in_a_row > 3);
        }
        self.last = [self.last[1], letter];
    }

    fn cost(self) -> usize {
        let by_length = match self.letters {
            0 => return 0,
            1..=4 => 125,
            5..=7 => 190,
            8..=10 => 210,
            letters => 250 + LETTER_AFTER_TEN * (letters - 10),
        };
        let is_romance = self.letters > 3 && matches!(self.last, [_, 'a' | 'o'] | ['a' | 'o', 's']);
        by_length
            + ACCENT * self.accents
            + LETTER_IN_CLUSTER * self.clustered
            + if is_romance { ROMANCE_ENDING } else { 0 }
    }
}
