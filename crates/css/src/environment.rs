#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Environment {
    pub viewport_width: f32,
    pub viewport_height: f32,
    pub color_scheme: ColorScheme,
    /// The size of `medium`, and of `1rem` until the root element sets its own size.
    pub font_size: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ColorScheme {
    Light,
    Dark,
}
