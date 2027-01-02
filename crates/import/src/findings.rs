use std::collections::BTreeMap;

const MOST_EXAMPLES: usize = 5;

/// What does not work here, or not in the same way: how often each `F` came up, with some examples.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Findings<F>(BTreeMap<F, (usize, Vec<String>)>);

impl<F> Default for Findings<F> {
    fn default() -> Self {
        Self(BTreeMap::new())
    }
}

impl<F: Copy + Ord> Findings<F> {
    pub fn add(&mut self, finding: F, example: impl Into<String>) {
        self.add_many(finding, 1, vec![example.into()]);
    }

    pub fn merge(&mut self, other: Self) {
        for (finding, (count, examples)) in other.0 {
            self.add_many(finding, count, examples);
        }
    }

    fn add_many(&mut self, finding: F, count: usize, examples: Vec<String>) {
        let (known, shown) = self.0.entry(finding).or_default();
        *known += count;
        for example in examples {
            if shown.len() < MOST_EXAMPLES && !shown.contains(&example) {
                shown.push(example);
            }
        }
    }

    /// The same with another name for each finding.
    pub fn map<G: Copy + Ord>(self, name: impl Fn(F) -> G) -> Findings<G> {
        let mut named = Findings::default();
        for (finding, (count, examples)) in self.0 {
            named.add_many(name(finding), count, examples);
        }
        named
    }

    pub fn iter(&self) -> impl Iterator<Item = (F, usize, &[String])> {
        let findings = self.0.iter();
        findings.map(|(finding, (count, examples))| (*finding, *count, &**examples))
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}
