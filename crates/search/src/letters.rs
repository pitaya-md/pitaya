/// The set of characters in a text. Characters outside `a-z0-9` share the remaining bits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Letters(u64);

impl Letters {
    pub fn of(folded: &str) -> Self {
        Self(folded.chars().fold(0, |bits, character| {
            let bit = match character {
                'a'..='z' => character as u32 - 'a' as u32,
                '0'..='9' => 26 + character as u32 - '0' as u32,
                other => 36 + other as u32 % 28,
            };
            bits | 1 << bit
        }))
    }

    pub fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// How many characters one of the texts has and the other lacks. Each edit changes at most one
    /// of each, so texts that are `edits` apart never lack more than `edits` on either side.
    pub fn can_be_within(self, other: Self, edits: u32) -> bool {
        (self.0 & !other.0).count_ones() <= edits && (other.0 & !self.0).count_ones() <= edits
    }
}
