//! Reads the days that Notion writes for people, in the format and language of whoever exported.

use jiff::civil::Date;

/// The names of the months, also as they are written after a day.
const MONTHS: [&str; 12] = [
    "january janvier januar januari enero janeiro gennaio tammikuu styczeń stycznia \
     январь января ocak",
    "february février februar februari febrero fevereiro febbraio helmikuu luty lutego \
     февраль февраля şubat",
    "march mars märz marzo março maart mrt marts maaliskuu marzec marca март марта mart",
    "april avril abril aprile huhtikuu kwiecień kwietnia апрель апреля nisan",
    "may mai mayo maio maggio mei maj toukokuu maja май мая mayıs",
    "june juin juni junio junho giugno kesäkuu czerwiec czerwca июнь июня haziran",
    "july juillet juli julio julho luglio heinäkuu lipiec lipca июль июля temmuz",
    "august août agosto augustus augusti elokuu sierpień sierpnia август августа ağustos",
    "september septembre septiembre setembro settembre syyskuu wrzesień września \
     сентябрь сентября eylül",
    "october octobre oktober octubre outubro ottobre lokakuu październik października \
     октябрь октября ekim",
    "november novembre noviembre novembro listopad listopada ноябрь ноября kasım",
    "december décembre dezember diciembre dezembro dicembre desember joulukuu grudzień \
     grudnia декабрь декабря aralık",
];
const MARKS: &str = "/.-年月日년월일";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Order {
    DayFirst,
    MonthFirst,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Day {
    Known(Date),
    /// Two numbers that could both be the month.
    Unclear {
        year: i16,
        first: i8,
        second: i8,
    },
}

/// The first day of a value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Stamp {
    day: Day,
    /// Which number comes first, when this value alone tells.
    pub order: Option<Order>,
    /// There is an hour or a second day too.
    pub has_more: bool,
}

impl Stamp {
    pub(crate) fn known(day: Date, has_more: bool) -> Self {
        Self {
            day: Day::Known(day),
            order: None,
            has_more,
        }
    }

    /// `machine` is what the page says for programs, and `year` the one that a value without any is in.
    pub(crate) fn read(text: &str, machine: Option<&str>, year: Option<i16>) -> Option<Self> {
        let (start, has_end) = match text.split_once('→') {
            Some((start, _)) => (start, true),
            None => (text, false),
        };
        let (start, has_hour) = without_hour(start.trim().trim_start_matches('@'));
        let machine = machine.and_then(|machine| machine.get(..10)?.parse().ok());
        let (day, order) = match machine {
            Some(day) => (Day::Known(day), None),
            None => read_day(start.trim(), year)?,
        };
        Some(Self {
            day,
            order,
            has_more: has_end || has_hour,
        })
    }

    /// The day as Pitaya stores it. `order` is that of the column.
    pub(crate) fn day(&self, order: Option<Order>) -> Option<String> {
        let day = match (self.day, order) {
            (Day::Known(day), _) => day,
            (Day::Unclear { .. }, None) => return None,
            (
                Day::Unclear {
                    year,
                    first,
                    second,
                },
                Some(Order::DayFirst),
            ) => Date::new(year, second, first).ok()?,
            (
                Day::Unclear {
                    year,
                    first,
                    second,
                },
                Some(Order::MonthFirst),
            ) => Date::new(year, first, second).ok()?,
        };
        Some(day.to_string())
    }
}

/// An hour is always last, with its time zone.
fn without_hour(text: &str) -> (&str, bool) {
    let Some((before, _)) = text.split_once(':') else {
        return (text, false);
    };
    let day = before.trim_end_matches(|c: char| c.is_ascii_digit());
    (
        day.trim_end_matches([' ', ',', 'T', '\u{a0}', '\u{202f}']),
        true,
    )
}

fn read_day(text: &str, year: Option<i16>) -> Option<(Day, Option<Order>)> {
    let mut numbers = Vec::new();
    let mut words = Vec::new();
    let is_gap = |c: char| c.is_whitespace() || c == ',' || MARKS.contains(c);
    for part in text.split(is_gap).filter(|part| !part.is_empty()) {
        match part.parse::<i16>() {
            Ok(number) if number >= 0 => numbers.push((number, part.len())),
            _ if part.chars().any(|c| c.is_ascii_digit()) => return None,
            _ if part == "de" => {}
            _ => words.push(part),
        }
    }
    match (&*words, &*numbers) {
        ([], [(year, 4), (month, _), (day, _)]) => {
            let day = Date::new(*year, small(*month)?, small(*day)?).ok()?;
            Some((Day::Known(day), None))
        }
        ([], [(first, 1..=2), (second, 1..=2), (year, 4)]) => {
            let (first, second) = (small(*first)?, small(*second)?);
            let order = match (first > 12, second > 12) {
                (true, false) => Some(Order::DayFirst),
                (false, true) => Some(Order::MonthFirst),
                (true, true) => return None,
                (false, false) if first == second => {
                    let day = Date::new(*year, first, second).ok()?;
                    return Some((Day::Known(day), None));
                }
                (false, false) => None,
            };
            let year = *year;
            Some((
                Day::Unclear {
                    year,
                    first,
                    second,
                },
                order,
            ))
        }
        ([month], [(day, 1..=2), rest @ ..]) => {
            let year = match rest {
                [] => year?,
                [(year, 4)] => *year,
                _ => return None,
            };
            let day = Date::new(year, month_of(month)?, small(*day)?).ok()?;
            Some((Day::Known(day), None))
        }
        _ => None,
    }
}

fn small(number: i16) -> Option<i8> {
    i8::try_from(number).ok()
}

/// The month with this name, or the one month with a name that begins so.
fn month_of(name: &str) -> Option<i8> {
    let name = name.to_lowercase();
    let name = name.trim_end_matches('.');
    let name = name
        .strip_suffix("kuuta")
        .map_or(name.to_owned(), |name| format!("{name}kuu"));
    let months = || (1..).zip(MONTHS);
    let exact = months().find(|(_, names)| names.split(' ').any(|known| known == name));
    if let Some((month, _)) = exact {
        return Some(month);
    }
    if name.chars().count() < 3 {
        return None;
    }
    let mut short =
        months().filter(|(_, names)| names.split(' ').any(|long| long.starts_with(&*name)));
    let (month, _) = short.next()?;
    short.next().is_none().then_some(month)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_day_is_read_or_left_alone_but_never_guessed() {
        let read = |text: &str| {
            let stamp = Stamp::read(text, None, Some(2025))?;
            Some((stamp.day(stamp.order)?, stamp.has_more))
        };
        for (text, day, has_more) in [
            ("@March 1, 2024", "2024-03-01", false),
            ("@March 1, 2024 3:00 PM (GMT+2)", "2024-03-01", true),
            ("March 1, 2024 → March 5, 2024", "2024-03-01", true),
            ("1 de março de 2024 14:30", "2024-03-01", true),
            ("1 juil. 2024", "2024-07-01", false),
            ("Sept 9", "2025-09-09", false),
            ("2024/03/01", "2024-03-01", false),
            ("2024年3月1日", "2024-03-01", false),
            ("2024-03-01T10:00", "2024-03-01", true),
            ("31/12/2024", "2024-12-31", false),
            ("12/31/2024", "2024-12-31", false),
            ("1. maaliskuuta 2024", "2024-03-01", false),
        ] {
            assert_eq!(read(text), Some((day.to_owned(), has_more)), "{text}");
        }
        for text in [
            "03/04/2024",
            "Yesterday",
            "1 jui 2024",
            "February 30, 2024",
            "31/31/2024",
            "",
        ] {
            assert_eq!(read(text), None, "{text}");
        }
        let unclear = Stamp::read("03/04/2024", None, None).unwrap();
        assert_eq!(unclear.day(Some(Order::DayFirst)).unwrap(), "2024-04-03");
        let machine = Stamp::read("Today", Some("2024-03-01T10:00Z"), None).unwrap();
        assert_eq!(machine.day(None).unwrap(), "2024-03-01");
    }
}
