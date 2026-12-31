use std::ops::Range;

pub(crate) struct WikiLinkScan {
    pub(crate) target: Range<usize>,
    pub(crate) subpath: Option<SubpathScan>,
    pub(crate) alias: Option<Range<usize>>,
    pub(crate) end: usize,
}

pub(crate) enum SubpathScan {
    Heading(Range<usize>),
    Block(Range<usize>),
}

/// Scans `[[target#subpath|alias]]` with `at` on the first bracket and `close` on the first `]`
/// after the opening brackets, on the same line. A lone `]` rejects the link.
pub(crate) fn scan(text: &str, at: usize, close: usize) -> Option<WikiLinkScan> {
    let start = at + 2;
    if text.as_bytes().get(close + 1) != Some(&b']') {
        return None;
    }
    let inner = &text[start..close];
    let pipe = inner.find('|');
    // A table cell escapes the pipe as `[[target\|alias]]`.
    let path = pipe.map_or(inner, |pipe| {
        inner[..pipe].strip_suffix('\\').unwrap_or(&inner[..pipe])
    });
    let marker = path.find(['#', '^']);
    let target = trimmed(text, start..start + marker.unwrap_or(path.len()));
    let subpath = marker.map(|marker| {
        let rest = &path[marker..];
        let skip = if rest.starts_with("#^") { 2 } else { 1 };
        let range = trimmed(text, start + marker + skip..start + path.len());
        if rest[..skip].ends_with('^') {
            SubpathScan::Block(range)
        } else {
            SubpathScan::Heading(range)
        }
    });
    Some(WikiLinkScan {
        target,
        subpath,
        alias: pipe
            .map(|pipe| trimmed(text, start + pipe + 1..close))
            .filter(|alias| !alias.is_empty()),
        end: close + 2,
    })
}

fn trimmed(text: &str, range: Range<usize>) -> Range<usize> {
    let inner = &text[range.clone()];
    let start = range.start + inner.len() - inner.trim_start().len();
    start..start + inner.trim().len()
}
