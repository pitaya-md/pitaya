use text::Pairs;

const CLOSING: &[(char, char)] = &[
    ('(', ')'),
    ('[', ']'),
    ('{', '}'),
    ('"', '"'),
    ('\'', '\''),
    ('`', '`'),
];

/// In code, and in files that are not Markdown.
pub const PLAIN: Pairs = Pairs {
    closing: CLOSING,
    around: &[],
};

pub const MARKDOWN: Pairs = Pairs {
    closing: CLOSING,
    around: &['*', '_', '~', '='],
};
