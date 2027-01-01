use markdown::Value;

/// Longer than any sign or code of a currency.
const LONGEST_UNIT: usize = 5;

/// Reads a number as Notion formats it, such as `-R$1,234.5` or `15%`, and what stood around it.
/// `1.234,5` has another format, and is not read at all rather than read wrong.
pub(crate) fn number(text: &str) -> Option<(Value, String)> {
    let text = text.trim();
    let start = text.find(|c: char| c.is_ascii_digit())?;
    let end = text.rfind(|c: char| c.is_ascii_digit())? + 1;
    let (before, digits, after) = (&text[..start], &text[start..end], &text[end..]);
    let (before, digits) = match before.strip_suffix('.') {
        Some(before) => (before, format!("0.{digits}")),
        None => (before, digits.to_owned()),
    };
    let minuses = before.matches(['-', '\u{2212}']).count();
    let unit = format!("{before}{after}").replace(['-', '\u{2212}'], "");
    let unit = unit.split_whitespace().collect::<Vec<_>>().join(" ");
    if minuses > 1 || after.contains(['-', '\u{2212}']) || unit.chars().count() > LONGEST_UNIT {
        return None;
    }
    let (whole, rest) = match digits.find(['.', 'e']) {
        Some(at) => digits.split_at(at),
        None => (&*digits, ""),
    };
    let mut groups = whole.split(',');
    let first = groups.next()?;
    let is_grouped = whole.contains(',');
    let is_whole = |part: &str| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit());
    if !is_whole(first)
        || (is_grouped && first.len() > 3)
        || !groups.all(|group| group.len() == 3 && is_whole(group))
        || rest.contains(',')
    {
        return None;
    }
    let sign = if minuses == 1 { "-" } else { "" };
    let plain = format!("{sign}{}{rest}", whole.replace(',', ""));
    let value = match plain.parse() {
        Ok(number) if rest.is_empty() => Value::Integer(number),
        _ => Value::Float(
            plain
                .parse()
                .ok()
                .filter(|number: &f64| number.is_finite())?,
        ),
    };
    Some((value, unit))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_number_is_read_or_left_alone_but_never_guessed() {
        for (text, value, unit) in [
            ("67.3", Value::Float(67.3), ""),
            ("R$67.3", Value::Float(67.3), "R$"),
            ("-$1,234.56", Value::Float(-1234.56), "$"),
            ("$-5", Value::Integer(-5), "$"),
            ("15%", Value::Integer(15), "%"),
            ("1,234,567 kr", Value::Integer(1_234_567), "kr"),
            ("1e+21", Value::Float(1e21), ""),
            (".5", Value::Float(0.5), ""),
        ] {
            assert_eq!(number(text), Some((value, unit.to_owned())), "{text}");
        }
        for text in [
            "",
            "n/a",
            "1.234,56",
            "1,5",
            "1 234",
            "2024-03-01",
            "1.2.3",
            "12 apples",
        ] {
            assert_eq!(number(text), None, "{text}");
        }
    }
}
