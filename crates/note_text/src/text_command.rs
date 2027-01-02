use std::ops::Range;

use icons::IconName;
use language::{Language, Text, tr};
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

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

    pub fn label(self) -> Text {
        match self {
            Self::Heading1 => tr!("Heading 1"),
            Self::Heading2 => tr!("Heading 2"),
            Self::Heading3 => tr!("Heading 3"),
            Self::Bold => tr!("Bold"),
            Self::Italic => tr!("Italic"),
            Self::InlineFormula => tr!("Inline Formula"),
            Self::Link => tr!("Link"),
            Self::BulletedList => tr!("Bulleted List"),
            Self::NumberedList => tr!("Numbered List"),
            Self::TaskList => tr!("Task List"),
            Self::Quote => tr!("Quote"),
            Self::Strikethrough => tr!("Strikethrough"),
            Self::InlineCode => tr!("Inline Code"),
            Self::CodeBlock => tr!("Code Block"),
            Self::FormulaBlock => tr!("Formula Block"),
            Self::Callout => tr!("Callout"),
            Self::Image => tr!("Image"),
            Self::Table => tr!("Table"),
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
    fn aliases(self) -> &'static [Text] {
        match self {
            Self::Heading1 => const { &[tr!("h1"), tr!("title")] },
            Self::Heading2 => const { &[tr!("h2"), tr!("title")] },
            Self::Heading3 => const { &[tr!("h3"), tr!("title")] },
            Self::Bold => const { &[tr!("strong")] },
            Self::Italic => const { &[tr!("emphasis")] },
            Self::InlineFormula | Self::FormulaBlock => {
                const { &[tr!("math"), tr!("equation"), tr!("latex")] }
            }
            Self::Link => const { &[tr!("url")] },
            Self::BulletedList => const { &[tr!("unordered"), tr!("ul")] },
            Self::NumberedList => const { &[tr!("ordered"), tr!("ol")] },
            Self::TaskList => const { &[tr!("checkbox"), tr!("todo")] },
            Self::Quote => const { &[tr!("blockquote")] },
            Self::CodeBlock => const { &[tr!("fence"), tr!("code")] },
            Self::Callout => const { &[tr!("note"), tr!("admonition")] },
            Self::Image => const { &[tr!("picture")] },
            Self::InlineCode => const { &[tr!("code")] },
            Self::Strikethrough | Self::Table => &[],
        }
    }

    /// Whether one of the other words or the label begins like this in some language. Guides use the
    /// English names.
    fn is_also_called(self, query: &str) -> bool {
        let names = self.aliases().iter().copied().chain([self.label()]);
        let mut names = names.flat_map(|name| Language::ALL.map(|own| name.in_language(own)));
        let query = without_accents(query);
        names.any(|name| without_accents(name).starts_with(&query))
    }

    /// How well a query in lower case finds the command, the best first, with the part of the label
    /// that it is.
    fn rank(self, query: &str) -> Option<(u8, Option<Range<usize>>)> {
        if query.is_empty() {
            return Some((0, None));
        }
        // Only ASCII letters change here, so that positions stay right.
        let label = self.label().as_str().to_ascii_lowercase();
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
        if self.is_also_called(query) {
            return Some((2, None));
        }
        label.find(query).map(|start| (3, found(start)))
    }
}

fn without_accents(text: &str) -> String {
    text.nfd()
        .filter(|character| !is_combining_mark(*character))
        .flat_map(char::to_lowercase)
        .collect()
}
