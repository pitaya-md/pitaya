use std::collections::BTreeMap;

use crate::random::Random;

const DRAWS: usize = 2_000;

/// A mean, and where it would fall in 95 of 100 other sets of questions like this one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Estimate {
    pub mean: f64,
    pub low: f64,
    pub high: f64,
}

impl Estimate {
    /// Draws whole families, because questions about the same facts succeed and fail together.
    pub fn of<'a>(samples: impl IntoIterator<Item = (&'a str, f64)>) -> Option<Self> {
        let mut families: BTreeMap<&str, (f64, f64)> = BTreeMap::new();
        for (family, value) in samples {
            let (sum, count) = families.entry(family).or_default();
            *sum += value;
            *count += 1.0;
        }
        let families: Vec<(f64, f64)> = families.into_values().collect();
        if families.is_empty() {
            return None;
        }
        let mean = |families: &mut dyn Iterator<Item = &(f64, f64)>| {
            let (sum, count) = families.fold((0.0, 0.0), |(sum, count), family| {
                (sum + family.0, count + family.1)
            });
            sum / count
        };
        let mut random = Random::new(0);
        let mut means: Vec<f64> = (0..DRAWS)
            .map(|_| mean(&mut (0..families.len()).map(|_| random.pick(&families))))
            .collect();
        means.sort_by(f64::total_cmp);
        Some(Self {
            mean: mean(&mut families.iter()),
            low: means[DRAWS / 40],
            high: means[DRAWS - 1 - DRAWS / 40],
        })
    }
}

/// The value that `percent` of the items do not pass. The items need an order.
pub fn percentile<T: Copy>(sorted: &[T], percent: usize) -> Option<T> {
    let last = sorted.len().checked_sub(1)?;
    sorted.get((last * percent + 50) / 100).copied()
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    #[test]
    fn questions_of_one_family_do_not_count_as_independent() {
        let samples = |families: usize| {
            let names: Vec<String> = (0..40).map(|n| (n % families).to_string()).collect();
            let samples = names.iter().enumerate();
            let samples: Vec<(&str, f64)> = samples
                .map(|(n, name)| (name.as_str(), ((n % families) % 2) as f64))
                .collect();
            Estimate::of(samples).unwrap()
        };
        let (few, many) = (samples(4), samples(40));
        assert_eq!((few.mean, many.mean), (0.5, 0.5));
        assert!(few.high - few.low > many.high - many.low);
    }

    #[test]
    fn percentiles_are_items_of_the_list() {
        let items = [1, 2, 3, 4, 100];
        assert_eq!(percentile(&items, 50), Some(3));
        assert_eq!(percentile(&items, 100), Some(100));
        assert_eq!(percentile::<usize>(&[], 50), None);
    }
}
