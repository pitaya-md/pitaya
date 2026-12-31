use gpui::{Background, Edges, Hsla, Pixels, TextStyle, black, hsla, px, transparent_black};

/// How an editor looks before decorations apply.
#[derive(Clone, Debug, PartialEq)]
pub struct EditorStyle {
    pub text: TextStyle,
    pub background: Background,
    pub caret: Hsla,
    pub caret_width: Pixels,
    pub selection: Hsla,
    /// Behind the text that a search found, and behind the match that is selected.
    pub search_match: Hsla,
    pub selected_search_match: Hsla,
    /// Behind the brackets that belong together when a caret is beside one of them.
    pub matching_bracket: Hsla,
    /// Behind the lines with a caret, which `None` leaves out.
    pub caret_line: Option<Hsla>,
    /// Space around the text. It scrolls with the text.
    pub padding: Edges<Pixels>,
    /// Centers the text in a column of this width when the editor is wider.
    pub max_text_width: Option<Pixels>,
    /// The width of a tab, in widths of the digit zero.
    pub tab_size: u8,
    /// Whether text that is wider than the column goes on in another row. Without it, an editor with
    /// several lines scrolls sideways. A single line never wraps.
    pub wraps: bool,
    /// The color of the line numbers in the margin. `None` leaves them out.
    pub line_numbers: Option<Hsla>,
}

impl Default for EditorStyle {
    fn default() -> Self {
        Self {
            text: TextStyle::default(),
            background: transparent_black().into(),
            caret: black(),
            caret_width: px(2.),
            selection: hsla(0.6, 0.9, 0.6, 0.35),
            search_match: hsla(0.14, 1., 0.5, 0.3),
            selected_search_match: hsla(0.14, 1., 0.5, 0.7),
            matching_bracket: transparent_black(),
            caret_line: None,
            padding: Edges::all(px(16.)),
            max_text_width: None,
            tab_size: 4,
            wraps: true,
            line_numbers: None,
        }
    }
}
