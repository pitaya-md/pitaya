use language::{Text, tr};

use crate::render::{
    BUILT_IN, Context, Filter, ISO_DATE, is_name, placeholders, render_value, split_outside_syntax,
};

/// The part of the menu of values that an entry belongs to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValueGroup {
    pub label: Text,
    pub options: Vec<ValueOption>,
}

/// A value to put in a template.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValueOption {
    pub expression: String,
    pub label: String,
    /// What the value gives now.
    pub example: String,
}

/// A part of a template body or a file name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Segment<'a> {
    Text(&'a str),
    /// The expression between `{{` and `}}`, which the editor shows as a chip.
    Value(String),
}

const DATES: Text = tr!("Dates");
const NEW_NOTE: Text = tr!("The new note");
const VAULT: Text = tr!("Vault");
const CUSTOM: Text = tr!("Custom");

/// The values in the menu: the group, the expression and the label.
const MENU: [(Text, &str, Text); 7] = [
    (DATES, "date.today", tr!("Today")),
    (DATES, "date.week", tr!("Week number")),
    (DATES, "date.year", tr!("Year")),
    (DATES, "now | date(\"HH:mm\")", tr!("Time now")),
    (NEW_NOTE, "note.title", tr!("Note name")),
    (NEW_NOTE, "note.folder", tr!("Folder")),
    (VAULT, "vault.name", tr!("Vault name")),
];

/// One blank between words and around `|`.
fn normalize(expression: &str) -> String {
    let words: Vec<_> = expression.split_whitespace().collect();
    let parts: Vec<_> = words
        .join(" ")
        .split('|')
        .map(|part| part.trim().to_owned())
        .collect();
    parts.join(" | ").trim().to_owned()
}

/// The text of the chip for an expression.
pub fn value_label(expression: &str) -> String {
    let expression = normalize(expression);
    let entry = MENU.iter().find(|(_, other, _)| *other == expression);
    let label = entry.map(|(_, _, label)| *label).or_else(|| {
        Some(match expression.as_str() {
            "now" => tr!("Now"),
            "date.month" => tr!("Month"),
            "date.day" => tr!("Day"),
            "note.fileName" => tr!("File name"),
            "vault.path" => tr!("Vault path"),
            "template.name" => tr!("Template name"),
            _ => return None,
        })
    });
    label.map_or(expression, String::from)
}

/// The menu of values. The custom values of the template come last.
pub fn value_groups(context: &Context<'_>) -> Vec<ValueGroup> {
    let option = |expression: &str, label: &str| ValueOption {
        expression: expression.to_owned(),
        label: label.to_owned(),
        example: render_value(expression, context).unwrap_or_default(),
    };
    let mut groups: Vec<_> = [DATES, NEW_NOTE, VAULT]
        .into_iter()
        .map(|label| ValueGroup {
            label,
            options: MENU
                .iter()
                .filter(|(group, _, _)| *group == label)
                .map(|(_, expression, label)| option(expression, label.as_str()))
                .collect(),
        })
        .collect();
    let custom = context.custom.into_iter().flat_map(|custom| custom.keys());
    let custom: Vec<_> = custom.map(|name| option(name, name)).collect();
    if !custom.is_empty() {
        groups.push(ValueGroup {
            label: CUSTOM,
            options: custom,
        });
    }
    groups
}

/// Splits a template into its texts and values.
pub fn split_segments(source: &str) -> Vec<Segment<'_>> {
    let mut segments = Vec::new();
    let mut end = 0;
    for (range, expression) in placeholders(source) {
        if range.start > end {
            segments.push(Segment::Text(&source[end..range.start]));
        }
        segments.push(Segment::Value(normalize(expression)));
        end = range.end;
    }
    if end < source.len() {
        segments.push(Segment::Text(&source[end..]));
    }
    segments
}

/// The expressions of a file name that only has values, or nothing when it has other text.
pub fn file_name_parts(pattern: &str) -> Option<Vec<String>> {
    let segments = split_segments(pattern).into_iter();
    let parts = segments.filter_map(|segment| match segment {
        Segment::Value(expression) => Some(Some(expression)),
        Segment::Text(text) if text.trim().is_empty() => None,
        Segment::Text(_) => Some(None),
    });
    parts.collect()
}

pub fn file_name_pattern<'a>(parts: impl IntoIterator<Item = &'a str>) -> String {
    let parts = parts.into_iter().map(|part| format!("{{{{ {part} }}}}"));
    parts.collect::<Vec<_>>().join(" ")
}

/// Tells whether a template can have a custom value with this name.
pub fn is_custom_value_name(name: &str) -> bool {
    is_name(name) && !BUILT_IN.contains(&name)
}

/// A custom value as its form shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CustomValue {
    pub source: ValueSource,
    /// What to use when the value is empty.
    pub fallback: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ValueSource {
    /// Without a format, the ISO date.
    Date {
        format: String,
    },
    /// Without a format, hours and minutes.
    Time {
        format: String,
    },
    NoteTitle(Transform),
    NoteFolder(Transform),
    VaultName(Transform),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Transform {
    #[default]
    None,
    Lower,
    Upper,
    Title,
    Slug,
}

impl Transform {
    pub const ALL: [Self; 5] = [
        Self::None,
        Self::Lower,
        Self::Upper,
        Self::Title,
        Self::Slug,
    ];

    fn filter(self) -> Option<&'static str> {
        match self {
            Self::None => None,
            Self::Lower => Some("lower"),
            Self::Upper => Some("upper"),
            Self::Title => Some("title"),
            Self::Slug => Some("slug"),
        }
    }
}

impl CustomValue {
    pub fn expression(&self) -> String {
        let date = |format: &str, default: &str| {
            let format = Some(format.trim()).filter(|format| !format.is_empty());
            format!("now | date({})", quote(format.unwrap_or(default)))
        };
        let text = |name: &str, transform: Transform| match transform.filter() {
            Some(filter) => format!("{name} | {filter}"),
            None => name.to_owned(),
        };
        let mut expression = match &self.source {
            ValueSource::Date { format } => date(format, ISO_DATE),
            ValueSource::Time { format } => date(format, "HH:mm"),
            ValueSource::NoteTitle(transform) => text("note.title", *transform),
            ValueSource::NoteFolder(transform) => text("note.folder", *transform),
            ValueSource::VaultName(transform) => text("vault.name", *transform),
        };
        let fallback = self.fallback.trim();
        if !fallback.is_empty() {
            expression.push_str(&format!(" | default({})", quote(fallback)));
        }
        expression
    }

    /// Reads an expression back, or nothing when the form cannot show it.
    pub fn parse(expression: &str) -> Option<Self> {
        let parts = split_outside_syntax(expression, '|');
        let mut parts = parts.into_iter().filter(|part| !part.is_empty());
        let name = parts.next()?;
        let mut filters: Vec<_> = parts.map(Filter::parse).collect::<Result<_, _>>().ok()?;
        let fallback = filters.pop_if(|filter| filter.name == "default");
        let argument = |filter: Filter<'_>| filter.arguments.into_iter().next();
        let fallback = fallback.and_then(argument).unwrap_or_default();
        let filter = filters.pop();
        if !filters.is_empty() {
            return None;
        }
        let transform = || {
            let name = filter.as_ref().map(|filter| filter.name);
            let mut all = Transform::ALL.into_iter();
            all.find(|transform| transform.filter() == name)
        };
        let source = match name {
            "note.title" => ValueSource::NoteTitle(transform()?),
            "note.folder" => ValueSource::NoteFolder(transform()?),
            "vault.name" => ValueSource::VaultName(transform()?),
            "now" | "date.today" => {
                let filter = filter.filter(|filter| filter.name == "date")?;
                let format = argument(filter).unwrap_or_else(|| ISO_DATE.to_owned());
                if format.contains(['H', 'h', 'm', 's']) && !format.contains(['y', 'M', 'd', 'w']) {
                    ValueSource::Time { format }
                } else {
                    ValueSource::Date { format }
                }
            }
            _ => return None,
        };
        Some(Self { source, fallback })
    }
}

fn quote(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}
