use editor::Pairs;

const CLOSING: &[(char, char)] = &[
    ('(', ')'),
    ('[', ']'),
    ('{', '}'),
    ('"', '"'),
    ('\'', '\''),
    ('`', '`'),
];

/// In code, and in files that are not Markdown.
pub(crate) const PLAIN: Pairs = Pairs {
    closing: CLOSING,
    around: &[],
};

pub(crate) const MARKDOWN: Pairs = Pairs {
    closing: CLOSING,
    around: &['*', '_', '~', '='],
};
