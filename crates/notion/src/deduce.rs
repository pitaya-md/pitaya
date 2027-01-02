//! Finds the type of a property by its values, for an export that does not say it. A type holds only
//! when every value fits. What could be two things stays text.

use markdown::Value;
use properties::BuiltInType;

use crate::{
    column::{Kind, Sight},
    date::Stamp,
    number::number,
};

/// So many digits without anything between them are a phone or a code.
const LONGEST_NUMBER: usize = 9;
const CURRENCIES: &str = "$€£¥₹₩₽₺₫฿₪₱₴₦₡₲₵₸₼₾";

/// Where a link of a page leads.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Lead {
    Page,
    File,
}

/// `values` are those that are not empty, of a column with `row_count` rows. `lead` follows a link of
/// the value with an index.
pub(crate) fn kind(
    values: &[&str],
    row_count: usize,
    lead: impl Fn(usize, &str) -> Option<Lead>,
) -> Kind {
    let all = |fits: &dyn Fn(&str) -> bool| values.iter().all(|value| fits(value));
    let is_valid =
        |kind: BuiltInType| all(&|value| kind.validate(&Value::String(value.to_owned())).is_ok());
    if values.is_empty() {
        return Kind::Text;
    }
    // Notion always writes a checkbox, so one that is empty is something else.
    if values.len() == row_count && all(&|value| matches!(value, "Yes" | "No")) {
        return Kind::Checkbox;
    }
    let mut leads = Vec::new();
    let are_links = values.iter().enumerate().all(|(index, value)| {
        let links = links(value, |link| lead(index, link));
        leads.extend(links.iter().flatten().map(|(.., lead)| *lead));
        links.is_some()
    });
    if are_links {
        return match leads.contains(&Lead::Page) {
            true => Kind::Relation,
            false => Kind::File,
        };
    }
    let is_web = |value: &str| value.starts_with("http://") || value.starts_with("https://");
    if all(&is_web) && is_valid(BuiltInType::Url) {
        Kind::Url
    } else if all(&|value| value.contains('@')) && is_valid(BuiltInType::Email) {
        Kind::Email
    } else if all(&is_number) {
        Kind::Number
    } else if all(&|value| Stamp::read(value, None, None).is_some()) {
        Kind::Date
    } else {
        Kind::Text
    }
}

fn is_number(value: &str) -> bool {
    let Some((_, unit)) = number(value) else {
        return false;
    };
    let digits = value.trim_start_matches(|c: char| !c.is_ascii_digit());
    let run = digits.bytes().take_while(u8::is_ascii_digit).count();
    let is_code = run > LONGEST_NUMBER || (run > 1 && digits.starts_with('0'));
    // `v2` and `Q1` are names.
    let is_unit = unit.is_empty() || unit == "%" || unit.contains(|c| CURRENCIES.contains(c));
    !is_code && is_unit
}

pub(crate) fn sight(kind: Kind, value: &str, first_link: Option<String>) -> Sight {
    match kind {
        Kind::Relation => Sight::Link(first_link),
        Kind::Number => Sight::Number(number(value).map(|(_, unit)| unit)),
        Kind::Date => Sight::Stamp(Stamp::read(value, None, None)),
        Kind::Url | Kind::Email => Sight::Checked(value.to_owned()),
        _ => Sight::Any,
    }
}

/// The links in a value that has nothing else, each with its label, its address and where it leads:
/// `House (Projects/House.md), Boat (Projects/Boat.md)` or `a.png, b.png`. Nothing when a part of it
/// does not lead anywhere.
pub(crate) fn links<T>(
    value: &str,
    follow: impl Fn(&str) -> Option<T>,
) -> Option<Vec<(String, String, T)>> {
    let link = |part: &str| {
        let whole = follow(part).map(|lead| (String::new(), part.to_owned(), lead));
        whole.or_else(|| {
            let part = part.strip_suffix(')')?;
            // A name can have parentheses too.
            part.match_indices('(').find_map(|(at, _)| {
                let address = &part[at + 1..];
                let label = part[..at].trim();
                let label = label
                    .strip_prefix('[')
                    .and_then(|label| label.strip_suffix(']'))
                    .unwrap_or(label);
                Some((label.to_owned(), address.to_owned(), follow(address)?))
            })
        })
    };
    let mut links = Vec::new();
    let mut start = 0;
    let ends = value.match_indices(", ").map(|(at, _)| at);
    for end in ends.chain([value.len()]) {
        // A comma can also be a part of a name.
        if let Some(found) = link(value[start..end].trim()) {
            links.push(found);
            start = (end + 2).min(value.len());
        }
    }
    (start == value.len() && !links.is_empty()).then_some(links)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_type_is_found_only_when_every_value_has_it() {
        let lead = |_: usize, link: &str| match link {
            "a,%20b.md" | "c(1).md" => Some(Lead::Page),
            "x, y.png" => Some(Lead::File),
            _ => None,
        };
        let found = |values: &[&str]| kind(values, 2, lead).name();
        for (values, kind) in [
            (["Yes", "No"], "Checkbox"),
            (["Yes", "Maybe"], "Text"),
            (["12", "1,234.5"], "Number"),
            (["R$12", "R$3"], "Number"),
            (["007", "12"], "Text"),
            (["v1", "v2"], "Text"),
            (["5511999998888", "12"], "Text"),
            (["+55 11", "12"], "Text"),
            (["March 1, 2024", "2024/03/02"], "Date"),
            (["March 1, 2024", "March 2"], "Text"),
            (["March 1, 2024", "Soon"], "Text"),
            (["https://a.b/c", "http://d.e"], "URL"),
            (["a@b.co", "c@d.co"], "Email"),
            (["a@b.co", "@Ana"], "Text"),
            (
                ["A, b (a,%20b.md), C (1) (c(1).md)", "[C](c(1).md)"],
                "Relation",
            ),
            (["x, y.png", "x, y.png"], "Files & media"),
            (["C (c(1).md)", "D (d.md)"], "Text"),
            (["Open", "Open"], "Text"),
        ] {
            assert_eq!(found(&values).as_str(), kind, "{values:?}");
        }
        assert_eq!(kind(&["Yes"], 2, lead).name().as_str(), "Text");
        assert_eq!(kind(&[], 2, lead).name().as_str(), "Text");
    }
}
