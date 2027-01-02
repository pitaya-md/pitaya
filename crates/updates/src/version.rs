use language::tr;
use std::{cmp::Ordering, fmt, str::FromStr};

use thiserror::Error;

/// A version as <https://semver.org> defines it, without the part after a `+`, which says nothing
/// about the order.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Version {
    numbers: [u64; 3],
    /// What comes after the `-`. Empty for a finished version.
    stage: Vec<Identifier>,
}

/// Numbers come before texts.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
enum Identifier {
    Number(u64),
    Text(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error("{}", tr!("“{text}” is not a version", text = .0))]
pub struct NotAVersion(String);

impl Version {
    /// Whether it is a version to try out, such as `1.2.0-beta.1`.
    pub fn is_beta(&self) -> bool {
        !self.stage.is_empty()
    }
}

impl FromStr for Version {
    type Err = NotAVersion;

    fn from_str(text: &str) -> Result<Self, NotAVersion> {
        parse(text.strip_prefix('v').unwrap_or(text)).ok_or_else(|| NotAVersion(text.to_owned()))
    }
}

fn parse(text: &str) -> Option<Version> {
    let version = text.split('+').next()?;
    let (numbers, stage) = match version.split_once('-') {
        Some((numbers, stage)) => (numbers, Some(stage)),
        None => (version, None),
    };
    let numbers: Option<Vec<u64>> = numbers.split('.').map(number).collect();
    let stage: Option<Vec<_>> = stage.map_or(Some(Vec::new()), |stage| {
        stage.split('.').map(identifier).collect()
    });
    Some(Version {
        numbers: numbers?.try_into().ok()?,
        stage: stage?,
    })
}

fn number(text: &str) -> Option<u64> {
    let is_number = text.bytes().all(|byte| byte.is_ascii_digit());
    let is_plain = text == "0" || !text.starts_with('0');
    (is_number && is_plain).then(|| text.parse().ok())?
}

fn identifier(text: &str) -> Option<Identifier> {
    if !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit()) {
        return number(text).map(Identifier::Number);
    }
    let is_plain = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'-';
    (!text.is_empty() && text.bytes().all(is_plain)).then(|| Identifier::Text(text.to_owned()))
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        let numbers = self.numbers.cmp(&other.numbers);
        numbers
            .then_with(|| other.is_beta().cmp(&self.is_beta()))
            .then_with(|| self.stage.cmp(&other.stage))
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for Version {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [major, minor, patch] = self.numbers;
        write!(formatter, "{major}.{minor}.{patch}")?;
        for (index, identifier) in self.stage.iter().enumerate() {
            formatter.write_str(if index == 0 { "-" } else { "." })?;
            match identifier {
                Identifier::Number(number) => write!(formatter, "{number}")?,
                Identifier::Text(text) => formatter.write_str(text)?,
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    #[test]
    fn versions_have_the_order_of_semver() {
        let texts = [
            "0.9.10",
            "0.10.0",
            "1.0.0-alpha",
            "1.0.0-alpha.1",
            "1.0.0-beta.2",
            "1.0.0-beta.11",
            "1.0.0-rc.1",
            "1.0.0",
            "1.0.1",
        ];
        let versions = texts.map(|text| text.parse::<Version>().unwrap());
        assert!(versions.is_sorted_by(|left, right| left < right));
        assert_eq!(versions.map(|version| version.to_string()), texts);
        for wrong in [
            "",
            "1",
            "1.2",
            "1.2.3.4",
            "01.2.3",
            "1.2.3-",
            "1.2.3-../a",
            "1.2.x",
        ] {
            assert!(wrong.parse::<Version>().is_err(), "{wrong}");
        }
    }
}
