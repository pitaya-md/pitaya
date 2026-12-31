//! What a picture says to people who do not see it.

/// More than this is not told. Nobody listens to that much in one go.
const LONGEST: usize = 4_000;

/// A text in a picture, and its place: left, top, right and bottom.
pub(crate) type Words = (String, [f64; 4]);

/// The name of a picture and its words, row by row from the top, and from left to right.
pub(crate) fn in_one_line(name: &str, about: Option<&str>, mut words: Vec<Words>) -> String {
    sort_as_read(&mut words, |(_, area)| *area);
    let words: Vec<_> = words.iter().map(|(text, _)| clean(text)).collect();
    let words = words.join(", ");
    let parts = [about.map(clean), Some(words)].into_iter().flatten();
    let parts: Vec<_> = parts.filter(|part| !part.is_empty()).collect();
    if parts.is_empty() {
        return clean(name);
    }
    clean(&format!("{name}: {}", parts.join(". ")))
}

/// Row by row from the top, and each row from left to right.
pub(crate) fn sort_as_read<T>(parts: &mut [T], area: impl Fn(&T) -> [f64; 4]) {
    let middle = |part: &T| {
        let [_, top, _, bottom] = area(part);
        (top + bottom) / 2.
    };
    parts.sort_by(|one, other| middle(one).total_cmp(&middle(other)));
    // An arrow can have no height at all.
    let is_beside =
        |one: &T, next: &T| middle(next) <= area(one)[3] || area(next)[1] <= middle(one);
    for row in parts.chunk_by_mut(is_beside) {
        row.sort_by(|one, other| area(one)[0].total_cmp(&area(other)[0]));
    }
}

/// On one line, and not longer than somebody would listen to.
pub(crate) fn clean(text: &str) -> String {
    let mut line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.len() > LONGEST {
        line.truncate(line.floor_char_boundary(LONGEST));
        line.push('…');
    }
    line
}
