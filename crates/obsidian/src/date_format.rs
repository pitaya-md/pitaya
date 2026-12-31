/// The letters that mean a part of a date in Pitaya.
const OWN_LETTERS: &str = "yMdHmsw";
/// The letters that mean a part of a date in Moment, which Obsidian uses.
const MOMENT_LETTERS: &str = "AaDdEeGgHhkLlMmNoQSsWwXxYyZz";

/// Writes a date format of Obsidian as Pitaya does. Nothing when Pitaya cannot show such a date.
pub(crate) fn from_moment(format: &str) -> Option<String> {
    let mut converted = String::with_capacity(format.len());
    let mut rest = format;
    while let Some(first) = rest.chars().next() {
        if let Some((literal, after)) = rest.strip_prefix('[').and_then(|rest| rest.split_once(']'))
        {
            push_literal(&mut converted, literal)?;
            rest = after;
            continue;
        }
        let end = rest.find(|c| c != first).unwrap_or(rest.len());
        let (run, after) = rest.split_at(end);
        rest = after;
        if !MOMENT_LETTERS.contains(first) {
            push_literal(&mut converted, run)?;
            continue;
        }
        // `Do` is the day with its ending, such as `1st`.
        if rest.starts_with('o') {
            return None;
        }
        converted.push_str(match run {
            "YYYY" => "yyyy",
            "YY" => "yy",
            "MM" | "M" | "HH" | "H" | "mm" | "m" | "ss" | "s" => run,
            "DD" => "dd",
            "D" => "d",
            "WW" => "ww",
            "W" => "w",
            _ => return None,
        });
    }
    (!converted.is_empty()).then_some(converted)
}

fn push_literal(converted: &mut String, literal: &str) -> Option<()> {
    let is_plain = |c: char| !OWN_LETTERS.contains(c) && !matches!(c, '"' | '\\' | '{' | '}' | '|');
    literal
        .chars()
        .all(is_plain)
        .then(|| converted.push_str(literal))
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    #[test]
    fn a_format_is_converted_whole_or_not_at_all() {
        for (moment, own) in [
            ("YYYY-MM-DD", Some("yyyy-MM-dd")),
            ("YYYY/MM/D HH.mm", Some("yyyy/MM/d HH.mm")),
            ("YYYY-[W]WW", Some("yyyy-Www")),
            ("YYYY[ week ]WW", None),
            ("MMMM", None),
            ("dddd D", None),
            ("Do", None),
            ("hh:mm A", None),
            ("", None),
        ] {
            assert_eq!(from_moment(moment).as_deref(), own, "{moment}");
        }
    }
}
