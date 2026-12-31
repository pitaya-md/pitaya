pub(crate) const fn allowed_typos(characters: usize) -> u8 {
    match characters {
        0..=3 => 0,
        4..=7 => 1,
        _ => 2,
    }
}

pub(crate) enum Comparison {
    Within(u8),
    Beyond,
    /// Every term that starts with this many bytes of the candidate is beyond the limit.
    BeyondPrefix(usize),
}

pub(crate) const MAX_TYPOS: usize = 2;

/// Edit distance with adjacent swaps against a sorted run of candidates.
///
/// This runs the automaton of all alignments within the limit. States are kept for each byte of the
/// last candidate, so a caller that knows how much the next one shares with it skips that part.
pub(crate) struct TypoMatcher {
    ascii: [u64; 128],
    other: Vec<(char, u64)>,
    limit: usize,
    accept: u64,
    states: Vec<State>,
}

/// Bit `i` of `reached[e]` is set when the letters read so far line up with the first `i` letters
/// of the term within `e` edits.
#[derive(Clone, Copy)]
struct State {
    reached: [u64; MAX_TYPOS + 1],
    before: [u64; MAX_TYPOS + 1],
    last: u64,
}

impl TypoMatcher {
    /// `term` holds at most `MAX_TERM_CHARS` characters, so its places fit in one word.
    pub fn new(term: &str, limit: u8) -> Self {
        let mut matcher = Self {
            ascii: [0; 128],
            other: Vec::new(),
            limit: usize::from(limit).min(MAX_TYPOS),
            accept: 1 << term.chars().count(),
            states: Vec::new(),
        };
        for (place, character) in term.chars().enumerate() {
            let bit = 1 << place;
            if let Some(places) = matcher.ascii.get_mut(character as usize) {
                *places |= bit;
            } else {
                match matcher.other.iter_mut().find(|(c, _)| *c == character) {
                    Some((_, places)) => *places |= bit,
                    None => matcher.other.push((character, bit)),
                }
            }
        }
        matcher.states.push(State {
            reached: [0b1, 0b11, 0b111],
            before: [0; MAX_TYPOS + 1],
            last: 0,
        });
        matcher
    }

    /// `shared` counts the leading bytes that this candidate has in common with the last one.
    pub fn compare(&mut self, candidate: &str, shared: usize) -> Comparison {
        let mut shared = shared.min(self.states.len() - 1);
        while !candidate.is_char_boundary(shared) {
            shared -= 1;
        }
        self.states.truncate(shared + 1);
        let mut state = self.states[shared];
        for (offset, character) in candidate[shared..].char_indices() {
            state = self.step(&state, character);
            let end = shared + offset + character.len_utf8();
            self.states.resize(end + 1, state);
            if state.reached[self.limit] == 0 {
                return Comparison::BeyondPrefix(end);
            }
        }
        (0..=self.limit)
            .find(|edits| state.reached[*edits] & self.accept != 0)
            .map_or(Comparison::Beyond, |edits| Comparison::Within(edits as u8))
    }

    #[inline]
    fn step(&self, state: &State, character: char) -> State {
        let places = match self.ascii.get(character as usize) {
            Some(places) => *places,
            None => {
                let found = self.other.iter().find(|(c, _)| *c == character);
                found.map_or(0, |(_, places)| *places)
            }
        };
        let within = self.accept | (self.accept - 1);
        let swapped = places & (state.last >> 1);
        let mut reached = [(state.reached[0] & places) << 1, 0, 0];
        for edits in 1..=self.limit {
            let fewer = state.reached[edits - 1];
            let same = (state.reached[edits] & places) << 1;
            let extra = fewer;
            let replaced = fewer << 1;
            let missing = reached[edits - 1] << 1;
            let swap = (state.before[edits - 1] & swapped) << 2;
            reached[edits] = (same | extra | replaced | missing | swap) & within;
        }
        State {
            reached,
            before: state.reached,
            last: places,
        }
    }
}
