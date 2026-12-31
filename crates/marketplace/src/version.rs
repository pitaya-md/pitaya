use std::cmp::Ordering;

/// Whether `version` comes after `other`. A `v` in front means nothing, and `1.2.0-beta` comes
/// before `1.2.0`.
pub fn is_newer(version: &str, other: &str) -> bool {
    compare(version, other) == Ordering::Greater
}

pub(crate) fn plain(version: &str) -> &str {
    let version = version.trim();
    version.strip_prefix('v').unwrap_or(version)
}

fn compare(left: &str, right: &str) -> Ordering {
    let parts = |version: &str| {
        let version = plain(version).split('+').next().unwrap_or_default();
        let (numbers, stage) = match version.split_once('-') {
            Some((numbers, stage)) => (numbers, Some(stage.to_owned())),
            None => (version, None),
        };
        let numbers = numbers.split('.').map(|part| part.parse().unwrap_or(0));
        let mut numbers: Vec<u64> = numbers.collect();
        while numbers.last() == Some(&0) {
            numbers.pop();
        }
        (numbers, stage)
    };
    let ((left, left_stage), (right, right_stage)) = (parts(left), parts(right));
    left.cmp(&right)
        .then_with(|| match (left_stage, right_stage) {
            (None, Some(_)) => Ordering::Greater,
            (Some(_), None) => Ordering::Less,
            (left, right) => left.cmp(&right),
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_compared_by_number() {
        for (newer, older) in [
            ("1.10.0", "1.9.9"),
            ("v2", "1.9"),
            ("1.0.1", "1.0"),
            ("1.0.0", "1.0.0-beta"),
        ] {
            assert!(is_newer(newer, older), "{newer} {older}");
            assert!(!is_newer(older, newer), "{older} {newer}");
        }
        assert!(!is_newer("v1.0", "1.0.0"));
    }
}
