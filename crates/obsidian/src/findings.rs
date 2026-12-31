use std::collections::BTreeMap;

const MOST_EXAMPLES: usize = 5;

/// Something of Obsidian that does not work in Pitaya, or not in the same way.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Finding {
    CssSnippet,
    Dataview,
    /// A query that says which folder its notes are in, which is inside another one now.
    DataviewFolder,
    Templater,
    Canvas,
    Excalidraw,
    /// A link that no text could keep right.
    Link,
    Bookmark,
    PropertyType,
    DateFormat,
    AttachmentFolder,
    Hotkey,
    /// Excluded files that a regular expression names.
    ExcludedByExpression,
}

/// How often each finding came up, with some examples.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Findings(BTreeMap<Finding, (usize, Vec<String>)>);

impl Findings {
    pub fn add(&mut self, finding: Finding, example: impl Into<String>) {
        self.add_many(finding, 1, vec![example.into()]);
    }

    pub fn merge(&mut self, other: Self) {
        for (finding, (count, examples)) in other.0 {
            self.add_many(finding, count, examples);
        }
    }

    fn add_many(&mut self, finding: Finding, count: usize, examples: Vec<String>) {
        let (known, shown) = self.0.entry(finding).or_default();
        *known += count;
        for example in examples {
            if shown.len() < MOST_EXAMPLES && !shown.contains(&example) {
                shown.push(example);
            }
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = (Finding, usize, &[String])> {
        let findings = self.0.iter();
        findings.map(|(finding, (count, examples))| (*finding, *count, &**examples))
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}
