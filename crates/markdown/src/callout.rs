/// The types of callouts that have a look of their own, each with its other names.
const FAMILIES: &[&[&str]] = &[
    &["note"],
    &["abstract", "summary", "tldr"],
    &["info"],
    &["todo"],
    &["tip", "hint", "important"],
    &["success", "check", "done"],
    &["question", "help", "faq"],
    &["warning", "caution", "attention"],
    &["failure", "fail", "missing"],
    &["danger", "error"],
    &["bug"],
    &["example"],
    &["quote", "cite"],
];

/// The type whose look a callout with this type in lower case takes. Unknown types look like
/// notes.
pub fn callout_family(kind: &str) -> &'static str {
    callout_names(kind).map_or("note", |names| names[0])
}

/// The names of the type with this name in lower case, its own first. `None` for unknown types.
pub fn callout_names(kind: &str) -> Option<&'static [&'static str]> {
    FAMILIES.iter().find(|names| names.contains(&kind)).copied()
}
