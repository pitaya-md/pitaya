use gpui::WindowBackgroundAppearance;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Material {
    /// The sidebar material of `NSVisualEffectView`. `NSGlassEffectView` is for controls that float
    /// over content: as a sidebar over a white page it is white too.
    Vibrancy,
    /// The Windows 11 backdrop. It belongs to the whole window.
    Mica,
    Opaque,
}

impl Material {
    /// What a window that shows this material needs its own background to be.
    pub const fn window_background(self) -> WindowBackgroundAppearance {
        match self {
            Self::Mica => WindowBackgroundAppearance::MicaBackdrop,
            Self::Vibrancy | Self::Opaque => WindowBackgroundAppearance::Opaque,
        }
    }
}
