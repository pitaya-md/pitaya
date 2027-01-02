use crate::{Language, current};

/// `1234567` as `1,234,567`, or as `1.234.567` in Portuguese.
pub fn number(number: usize) -> String {
    grouped(number, current())
}

fn grouped(number: usize, language: Language) -> String {
    let separator = match language {
        Language::English => ',',
        Language::Portuguese => '.',
    };
    let digits = number.to_string();
    let mut grouped = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            grouped.push(separator);
        }
        grouped.push(digit);
    }
    grouped
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    #[test]
    fn groups_thousands() {
        assert_eq!(grouped(999, Language::English), "999");
        assert_eq!(grouped(1_234_567, Language::English), "1,234,567");
        assert_eq!(grouped(1_234_567, Language::Portuguese), "1.234.567");
    }
}
