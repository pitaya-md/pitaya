use css::{Color, FromCss};

use crate::ENVIRONMENT;

fn parse(source: &str) -> Option<Color> {
    Color::from_css(source, &ENVIRONMENT)
}

/// Compares channels in `0..=1`, as the color-mix tests of web-platform-tests do.
#[track_caller]
fn assert_color(source: &str, [red, green, blue, alpha]: [f32; 4]) {
    let color = parse(source).unwrap_or_else(|| panic!("`{source}` does not parse"));
    let actual = [color.red, color.green, color.blue, color.alpha];
    let is_close = actual
        .iter()
        .zip([red, green, blue, alpha])
        .all(|(actual, expected)| (actual - expected).abs() < 0.002);
    assert!(is_close, "`{source}` is {actual:?}");
}

#[track_caller]
fn assert_hex(source: &str, expected: &str) {
    let color = parse(source).unwrap_or_else(|| panic!("`{source}` does not parse"));
    assert_eq!(color.to_string(), expected, "`{source}`");
}

#[test]
fn reads_hex_and_named_colors() {
    assert_hex("#af3a03", "#af3a03");
    assert_hex("#F0a", "#ff00aa");
    assert_color("#ff000080", [1.0, 0.0, 0.0, 128.0 / 255.0]);
    assert_hex("RebeccaPurple", "#663399");
    assert_color("transparent", [0.0; 4]);
}

#[test]
fn rejects_syntax_that_css_rejects() {
    for source in [
        "#12",
        "rgb(1, 2)",
        "rgb(1, 2 3)",
        "rgb(1, 50%, 3)",
        "rgb(none, 1, 2)",
        "hsl(120, 50, 50)",
        "hwb(120, 10%, 20%)",
        "oklch(0.5, 0.1, 20)",
        "color-mix(in srgb, red 120%, blue)",
        "red blue",
    ] {
        assert_eq!(parse(source), None, "`{source}`");
    }
}

/// `color(srgb r g b / a)` from the expected column, which this crate does not parse.
fn parse_expected(source: &str) -> Color {
    let Some(arguments) = source.strip_prefix("color(srgb ") else {
        return parse(source).unwrap_or_else(|| panic!("`{source}` does not parse"));
    };
    let channels: Vec<f32> = arguments
        .trim_end_matches(')')
        .split([' ', '/'])
        .filter(|channel| !channel.is_empty())
        .map(|channel| channel.parse().unwrap_or(0.0))
        .collect();
    Color {
        red: channels[0],
        green: channels[1],
        blue: channels[2],
        alpha: channels.get(3).copied().unwrap_or(1.0),
    }
}

#[test]
fn agrees_with_web_platform_tests_on_color_mix() {
    let failures: Vec<_> = include_str!("fixtures/color-mix.tsv")
        .lines()
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| {
            let (source, expected) = line.split_once('\t').unwrap();
            let channels = |color: Color| [color.red, color.green, color.blue, color.alpha];
            let actual = parse(source).map(channels);
            let wanted = channels(parse_expected(expected));
            let is_close = actual.is_some_and(|actual| {
                let mut pairs = actual.iter().zip(wanted);
                pairs.all(|(actual, wanted)| (actual - wanted).abs() < 0.01)
            });
            (!is_close).then(|| format!("{source}: {actual:?}, not {wanted:?}"))
        })
        .collect();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
