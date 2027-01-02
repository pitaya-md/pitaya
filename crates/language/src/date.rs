use crate::{Language, Text, current, tr};

const MONTHS: [Text; 12] = [
    tr!("January"),
    tr!("February"),
    tr!("March"),
    tr!("April"),
    tr!("May"),
    tr!("June"),
    tr!("July"),
    tr!("August"),
    tr!("September"),
    tr!("October"),
    tr!("November"),
    tr!("December"),
];
const SHORT_MONTHS: [Text; 12] = [
    tr!("Jan"),
    tr!("Feb"),
    tr!("Mar"),
    tr!("Apr"),
    tr!("May", context: "short"),
    tr!("Jun"),
    tr!("Jul"),
    tr!("Aug"),
    tr!("Sep"),
    tr!("Oct"),
    tr!("Nov"),
    tr!("Dec"),
];
const WEEKDAYS: [Text; 7] = [
    tr!("Monday"),
    tr!("Tuesday"),
    tr!("Wednesday"),
    tr!("Thursday"),
    tr!("Friday"),
    tr!("Saturday"),
    tr!("Sunday"),
];
const SHORT_WEEKDAYS: [Text; 7] = [
    tr!("Mon"),
    tr!("Tue"),
    tr!("Wed"),
    tr!("Thu"),
    tr!("Fri"),
    tr!("Sat"),
    tr!("Sun"),
];

/// `month` is from 1 to 12.
pub fn month(month: u8) -> Text {
    nth(&MONTHS, month)
}

/// `month` is from 1 to 12.
pub fn short_month(month: u8) -> Text {
    nth(&SHORT_MONTHS, month)
}

/// `weekday` is from 1, for Monday, to 7.
pub fn weekday(weekday: u8) -> Text {
    nth(&WEEKDAYS, weekday)
}

/// `weekday` is from 1, for Monday, to 7.
pub fn short_weekday(weekday: u8) -> Text {
    nth(&SHORT_WEEKDAYS, weekday)
}

fn nth(names: &[Text], number: u8) -> Text {
    names[(usize::from(number) + names.len() - 1) % names.len()]
}

/// "Jan 5", or "5 de jan." in Portuguese.
pub fn short_date(month: u8, day: u8) -> String {
    short_date_in(current(), month, day)
}

/// "Jan 5, 2027", or "5 de jan. de 2027" in Portuguese.
pub fn short_date_with_year(year: i16, month: u8, day: u8) -> String {
    let date = short_date(month, day);
    tr!("{date}, {year}")
}

/// "January 5", or "5 de janeiro" in Portuguese.
pub fn long_date(month: u8, day: u8) -> String {
    long_date_in(current(), month, day)
}

/// "January 5, 2027", or "5 de janeiro de 2027" in Portuguese.
pub fn long_date_with_year(year: i16, month: u8, day: u8) -> String {
    let date = long_date(month, day);
    tr!("{date}, {year}")
}

/// "5th", or "5" in Portuguese.
pub fn day_of_month(day: u8) -> String {
    let ending = match (current(), day % 10, day % 100) {
        (Language::Portuguese, 1, 1) => "º",
        (Language::Portuguese, ..) => "",
        (Language::English, _, 11..=13) => "th",
        (Language::English, 1, _) => "st",
        (Language::English, 2, _) => "nd",
        (Language::English, 3, _) => "rd",
        (Language::English, ..) => "th",
    };
    format!("{day}{ending}")
}

fn long_date_in(language: Language, month_number: u8, day: u8) -> String {
    let month = month(month_number).in_language(language);
    match language {
        Language::English => format!("{month} {day}"),
        Language::Portuguese => format!("{day} de {}", month.to_lowercase()),
    }
}

fn short_date_in(language: Language, month: u8, day: u8) -> String {
    let month = short_month(month).in_language(language);
    match language {
        Language::English => format!("{month} {day}"),
        Language::Portuguese => format!("{day} de {month}"),
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    #[test]
    fn puts_the_day_where_the_language_has_it() {
        assert_eq!(short_date_in(Language::English, 1, 5), "Jan 5");
        assert_eq!(short_date_in(Language::Portuguese, 12, 31), "31 de dez.");
        assert_eq!(long_date_in(Language::Portuguese, 3, 31), "31 de março");
        assert_eq!(short_date_with_year(2027, 5, 1), "May 1, 2027");
        assert_eq!(weekday(7).in_language(Language::Portuguese), "Domingo");
    }
}
