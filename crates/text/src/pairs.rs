/// The characters that come in pairs at one place of a text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pairs {
    /// Typing the first one adds the second one behind the caret, or puts both around the selected
    /// text. The two are the same for quotes.
    pub closing: &'static [(char, char)],
    /// Characters that are only put around selected text, one on each side.
    pub around: &'static [char],
}

impl Pairs {
    pub fn closer(self, typed: char) -> Option<char> {
        let mut closing = self.closing.iter();
        closing.find(|(open, _)| *open == typed).map(|pair| pair.1)
    }

    pub fn around(self, typed: char) -> Option<char> {
        let is_around = self.around.contains(&typed);
        self.closer(typed).or(is_around.then_some(typed))
    }

    pub fn is_closer(self, typed: char) -> bool {
        self.closing.iter().any(|(_, close)| *close == typed)
    }
}
