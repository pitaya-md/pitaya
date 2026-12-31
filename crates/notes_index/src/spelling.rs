use vault::VaultPath;

use crate::{LinkSyntax, Snapshot, snapshot::FileId, target::Target};

/// The shortest text for `[[text]]` that leads to a file and has at least `parts` parts of its
/// path. `lead` is the `/` or `./` to start with. Nothing when a wikilink cannot say it.
pub(crate) fn wiki_target(
    files: &Snapshot,
    id: FileId,
    parts: usize,
    lead: &str,
    keep_extension: bool,
) -> Option<String> {
    let file = files.file(id)?;
    let place = (LinkSyntax::Wiki, &file.path);
    let text = path_end(files, id, place, parts, lead, keep_extension)?;
    let is_plain = !text.contains(['[', ']', '#', '|', '^']);
    is_plain.then_some(text)
}

/// The end of the path of a file, as long as a link needs to lead there. `place` has the syntax of
/// the link and the note that has it.
pub(crate) fn path_end(
    files: &Snapshot,
    id: FileId,
    (syntax, source): (LinkSyntax, &VaultPath),
    parts: usize,
    lead: &str,
    keep_extension: bool,
) -> Option<String> {
    let file = files.file(id)?;
    let find = |path: &str| {
        let starts = path.rmatch_indices('/').map(|(index, _)| index + 1);
        starts
            .chain([0])
            .skip(parts.saturating_sub(1).min(path.matches('/').count()))
            .map(|start| format!("{lead}{}", &path[start..]))
            .find(|text| {
                Target::of(syntax, text, source)
                    .and_then(|target| files.resolve(&target))
                    .is_some_and(|found| found.file == id)
            })
    };
    let path = file.path.as_str();
    let without_extension = path.len().checked_sub(".md".len());
    let without_extension = without_extension.filter(|_| file.path.is_markdown());
    match without_extension {
        Some(end) if !keep_extension => find(&path[..end]).or_else(|| find(path)),
        _ => find(path),
    }
}

/// The path of a file from the folder of the note at `source`.
pub(crate) fn relative_path(source: &VaultPath, to: &str) -> String {
    let folder = source.parent().unwrap_or_else(VaultPath::root);
    let folder: Vec<_> = folder.components().map(str::to_owned).collect();
    let target: Vec<_> = to.split('/').collect();
    let shared = folder
        .iter()
        .zip(&target[..target.len() - 1])
        .take_while(|(left, right)| left == *right)
        .count();
    let up = "../".repeat(folder.len() - shared);
    up + &target[shared..].join("/")
}

/// How a note writes the destinations of its Markdown links.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Escaping {
    /// `<path>`, where spaces and parentheses can stay.
    pub in_brackets: bool,
    /// Letters outside ASCII are percent-encoded too.
    pub is_ascii: bool,
}

/// Writes a path as the destination of a Markdown link.
pub(crate) fn encode_path(path: &str, escaping: Escaping) -> String {
    let mut encoded = String::with_capacity(path.len());
    for c in path.chars() {
        let encode = c.is_control()
            || "%#?<>\\&:`|\"".contains(c)
            || !escaping.in_brackets && (c.is_whitespace() || matches!(c, '(' | ')'))
            || escaping.is_ascii && !c.is_ascii();
        push_encoded(&mut encoded, c, encode);
    }
    encoded
}

/// Protects what would end the link in a fragment that is encoded already.
pub(crate) fn protect_fragment(fragment: &str) -> String {
    let mut protected = String::with_capacity(fragment.len());
    for c in fragment.chars() {
        let ends_link = c.is_whitespace() || matches!(c, '<' | '>' | '(' | ')' | '\\' | '&');
        push_encoded(&mut protected, c, ends_link);
    }
    protected
}

fn push_encoded(text: &mut String, c: char, encode: bool) {
    if !encode {
        text.push(c);
        return;
    }
    let mut buffer = [0; 4];
    for byte in c.encode_utf8(&mut buffer).bytes() {
        text.push_str(percent_encoding::percent_encode_byte(byte));
    }
}
