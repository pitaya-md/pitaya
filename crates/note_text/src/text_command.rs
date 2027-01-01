use std::ops::Range;

use icons::IconName;

/// A command for the text of a note, as the list after `/` shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextCommand {
    Heading1,
    Heading2,
    Heading3,
    Bold,
    Italic,
    InlineFormula,
    Link,
    BulletedList,
    NumberedList,
    TaskList,
    Quote,
    Strikethrough,
    InlineCode,
    CodeBlock,
    FormulaBlock,
    Callout,
    Image,
    Table,
}

impl TextCommand {
    /// In the order of the list.
    const ALL: [Self; 18] = [
        Self::Heading1,
        Self::Heading2,
        Self::Heading3,
        Self::Bold,
        Self::Italic,
        Self::InlineFormula,
        Self::Link,
        Self::BulletedList,
        Self::NumberedList,
        Self::TaskList,
        Self::Quote,
        Self::Strikethrough,
        Self::InlineCode,
        Self::CodeBlock,
        Self::FormulaBlock,
        Self::Callout,
        Self::Image,
        Self::Table,
    ];

    /// The ones that a query finds, the best first, each with the part of its label that matches.
    pub fn search(query: &str) -> Vec<(Self, Option<Range<usize>>)> {
        let query = query.to_ascii_lowercase();
        let found = Self::ALL.iter();
        let mut found: Vec<_> = found
            .filter_map(|command| Some((command.rank(&query)?, *command)))
            .collect();
        found.sort_by_key(|((rank, _), _)| *rank);
        let found = found.into_iter();
        found
            .map(|((_, highlight), command)| (command, highlight))
            .collect()
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Heading1 => "Heading 1",
            Self::Heading2 => "Heading 2",
            Self::Heading3 => "Heading 3",
            Self::Bold => "Bold",
            Self::Italic => "Italic",
            Self::InlineFormula => "Inline Formula",
            Self::Link => "Link",
            Self::BulletedList => "Bulleted List",
            Self::NumberedList => "Numbered List",
            Self::TaskList => "Task List",
            Self::Quote => "Quote",
            Self::Strikethrough => "Strikethrough",
            Self::InlineCode => "Inline Code",
            Self::CodeBlock => "Code Block",
            Self::FormulaBlock => "Formula Block",
            Self::Callout => "Callout",
            Self::Image => "Image",
            Self::Table => "Table",
        }
    }

    pub fn icon(self) -> IconName {
        match self {
            Self::Heading1 | Self::Heading2 | Self::Heading3 => IconName::Heading,
            Self::Bold => IconName::Bold,
            Self::Italic => IconName::Italic,
            Self::InlineFormula => IconName::Function,
            Self::Link => IconName::Link,
            Self::BulletedList => IconName::ListUnordered,
            Self::NumberedList => IconName::ListOrdered,
            Self::TaskList => IconName::ListChecklist,
            Self::Quote => IconName::Blockquote,
            Self::Strikethrough => IconName::Strikethrough,
            Self::InlineCode => IconName::Code,
            Self::CodeBlock => IconName::CodeBlock,
            Self::FormulaBlock => IconName::Variable,
            Self::Callout => IconName::ChatQuote,
            Self::Image => IconName::Image,
            Self::Table => IconName::Table,
        }
    }

    /// Other words that find it, in lower case.
    fn aliases(self) -> &'static [&'static str] {
        match self {
            Self::Heading1 => &["h1", "title"],
            Self::Heading2 => &["h2", "title"],
            Self::Heading3 => &["h3", "title"],
            Self::Bold => &["strong"],
            Self::Italic => &["emphasis"],
            Self::InlineFormula | Self::FormulaBlock => &["math", "equation", "latex"],
            Self::Link => &["url"],
            Self::BulletedList => &["unordered", "ul"],
            Self::NumberedList => &["ordered", "ol"],
            Self::TaskList => &["checkbox", "todo"],
            Self::Quote => &["blockquote"],
            Self::CodeBlock => &["fence"],
            Self::Callout => &["note", "admonition"],
            Self::Image => &["picture"],
            Self::Strikethrough | Self::InlineCode | Self::Table => &[],
        }
    }

    /// How well a query in lower case finds the command, the best first, with the part of the label
    /// that it is.
    fn rank(self, query: &str) -> Option<(u8, Option<Range<usize>>)> {
        if query.is_empty() {
            return Some((0, None));
        }
        // Only ASCII letters change here, so that positions stay right.
        let label = self.label().to_ascii_lowercase();
        let found = |start: usize| Some(start..start + query.len());
        let word = label
            .match_indices(query)
            .map(|(start, _)| start)
            .find(|start| *start == 0 || label[..*start].ends_with(' '));
        if let Some(start) = word {
            return Some((u8::from(start > 0), found(start)));
        }
        if label.replace(' ', "").starts_with(query) {
            return Some((1, None));
        }
        if self.aliases().iter().any(|alias| alias.starts_with(query)) {
            return Some((2, None));
        }
        label.find(query).map(|start| (3, found(start)))
    }
}
