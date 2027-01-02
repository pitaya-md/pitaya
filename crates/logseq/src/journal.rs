//! The names that Logseq gives to the page of a day.

use markdown::Date;

/// What a new graph has.
const DEFAULT: &str = "MMM do, yyyy";
const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
const DAYS: [&str; 7] = [
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
];

/// The day of the file of a journal, such as `2024_01_31`.
pub(crate) fn day_of(stem: &str) -> Option<Date> {
    let is_mark = |c: char| matches!(c, '_' | '-' | '.');
    let digits: String = stem.chars().filter(|c| !is_mark(*c)).collect();
    let is_day = digits.len() == 8 && digits.bytes().all(|byte| byte.is_ascii_digit());
    is_day
        .then(|| {
            Date::parse(&format!(
                "{}-{}-{}",
                &digits[..4],
                &digits[4..6],
                &digits[6..]
            ))
        })
        .flatten()
}

/// How the settings of a graph write a day.
pub(crate) fn title_format(config: &str) -> String {
    let lines = config.lines().map(str::trim_start);
    let mut lines = lines.filter_map(|line| line.strip_prefix(":journal/page-title-format"));
    let format = lines.find_map(|line| Some(line.split('"').nth(1)?.to_owned()));
    format.unwrap_or_else(|| DEFAULT.to_owned())
}

/// The title of the page of a day.
pub(crate) fn title(day: Date, format: &str) -> String {
    let month = MONTHS[usize::from(day.month() - 1) % 12];
    let weekday = DAYS[usize::from(day.weekday()) % 7];
    let number = day.day();
    let mut title = String::new();
    let mut rest = format;
    while let Some(first) = rest.chars().next() {
        if rest.starts_with("do") {
            title.push_str(&format!("{number}{}", ending(number)));
            rest = &rest[2..];
            continue;
        }
        if let Some(quoted) = rest.strip_prefix('\'') {
            let (text, after) = quoted.split_once('\'').unwrap_or((quoted, ""));
            title.push_str(text);
            rest = after;
            continue;
        }
        let end = rest.find(|c| c != first).unwrap_or(rest.len());
        let count = end / first.len_utf8();
        match (first, count) {
            ('y', 2) => title.push_str(&format!("{:02}", day.year() % 100)),
            ('y', _) => title.push_str(&format!("{:04}", day.year())),
            ('M', 1) => title.push_str(&day.month().to_string()),
            ('M', 2) => title.push_str(&format!("{:02}", day.month())),
            ('M', 3) => title.push_str(&month[..3]),
            ('M', _) => title.push_str(month),
            ('d', 1) => title.push_str(&number.to_string()),
            ('d', _) => title.push_str(&format!("{number:02}")),
            ('E', 1..=3) => title.push_str(&weekday[..3]),
            ('E', _) => title.push_str(weekday),
            _ => title.push_str(&rest[..end]),
        }
        rest = &rest[end..];
    }
    title
}

fn ending(number: u8) -> &'static str {
    match (number % 10, number) {
        (_, 11..=13) => "th",
        (1, _) => "st",
        (2, _) => "nd",
        (3, _) => "rd",
        _ => "th",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_day_has_the_title_that_the_graph_gives_it() {
        let day = day_of("2024_01_31").unwrap();
        for (format, text) in [
            (DEFAULT, "Jan 31st, 2024"),
            ("yyyy-MM-dd", "2024-01-31"),
            ("EEEE, dd.MM.yy", "Wednesday, 31.01.24"),
            ("E, d MMMM 'of' yyyy", "Wed, 31 January of 2024"),
        ] {
            assert_eq!(title(day, format), text);
        }
        assert_eq!(day_of("2024_13_31"), None);
        assert_eq!(day_of("Notes"), None);
        let config =
            "{:a 1\n ;; :journal/page-title-format \"x\"\n :journal/page-title-format \"yyyy\"}";
        assert_eq!(title_format(config), "yyyy");
    }
}
