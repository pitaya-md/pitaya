/// Where the properties of a note end. Every app has to find the same place, because the properties
/// and the body are two texts for the people who edit the note.
pub(crate) fn body_start(text: &str) -> usize {
    let opening = ["---\n", "---\r\n"]
        .into_iter()
        .find(|opening| text.starts_with(opening));
    let Some(opening) = opening else {
        return 0;
    };
    let Some(closing) = closing_line(text, opening.len()) else {
        return 0;
    };
    let line_ending = if text.contains("\r\n") { "\r\n" } else { "\n" };
    text[closing..]
        .find(line_ending)
        .map_or(text.len(), |end| closing + end + line_ending.len())
}

/// Finds `/^(---|\.\.\.)\s*$/m`, as JavaScript reads it: the spaces may go over several lines.
fn closing_line(text: &str, from: usize) -> Option<usize> {
    let mut start = from;
    loop {
        let line = &text[start..];
        let rest = line
            .strip_prefix("---")
            .or_else(|| line.strip_prefix("..."));
        if let Some(rest) = rest {
            let spaces = &rest[..rest.len() - rest.trim_start_matches(is_space).len()];
            if spaces.len() == rest.len() || spaces.contains(is_line_end) {
                return Some(start);
            }
        }
        let end = line.find(is_line_end)?;
        start += end + line[end..].chars().next()?.len_utf8();
    }
}

fn is_line_end(character: char) -> bool {
    matches!(character, '\n' | '\r' | '\u{2028}' | '\u{2029}')
}

fn is_space(character: char) -> bool {
    character == '\u{feff}' || (character.is_whitespace() && character != '\u{85}')
}
