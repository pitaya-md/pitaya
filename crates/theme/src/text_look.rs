use css::Color;

/// How a run of text looks when something else than the theme says so, such as a plugin. What it
/// leaves out stays as it is around the run.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextLook {
    pub color: Option<Color>,
    pub background_color: Option<Color>,
    pub weight: Option<f32>,
    pub is_italic: Option<bool>,
    pub line: Option<TextLine>,
    /// Rounds the background, in pixels.
    pub corner_radius: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextLine {
    pub is_through: bool,
    pub is_wavy: bool,
    /// The color of the text when it has none.
    pub color: Option<Color>,
}
