use gpui::{
    Background, Context, Hsla, IntoElement, NativeView, ParentElement, Pixels, Render, Styled,
    Subscription, Window, div,
};

use crate::{Material, SystemSettings, platform, settings};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BackdropStyle {
    /// The color of the window itself, which shows until something is drawn on it. Take the color
    /// of the page.
    pub window: Hsla,
    /// The color of this region, which covers half of the material where there is one.
    pub color: Background,
    pub corner_radius: Pixels,
    pub is_dark: bool,
}

/// How much of the material the color covers.
const COLOR_OPACITY: f32 = 0.5;

/// A region of a window that shows the system's material.
///
/// Put it first in a region, and the content after it in an element that
/// [occludes](gpui::InteractiveElement::occlude) it. The mouse otherwise reaches the system's view
/// instead of the content.
pub struct Backdrop {
    material: Material,
    style: BackdropStyle,
    surface: Option<NativeView>,
    _material_changes: Subscription,
}

impl Backdrop {
    pub fn new(style: BackdropStyle, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let material_changes =
            cx.observe_global_in::<SystemSettings>(window, |this, window, cx| {
                let material = settings(cx).material;
                if this.material != material {
                    this.show(material, window, cx);
                    cx.notify();
                }
            });
        let mut this = Self {
            material: Material::Opaque,
            style,
            surface: None,
            _material_changes: material_changes,
        };
        this.show(settings(cx).material, window, cx);
        this
    }

    pub fn material(&self) -> Material {
        self.material
    }

    pub fn set_style(&mut self, style: BackdropStyle, window: &Window, cx: &mut Context<Self>) {
        if self.style == style {
            return;
        }
        self.style = style;
        self.style_window(window, cx);
        cx.notify();
    }

    fn show(&mut self, material: Material, window: &mut Window, cx: &mut Context<Self>) {
        self.surface = None;
        self.material = material;
        window.set_background_appearance(material.window_background());
        match platform::surface(material, window, cx) {
            Ok(surface) => self.surface = surface,
            Err(error) => {
                log::error!("could not show {material:?}: {error:#}");
                self.material = Material::Opaque;
            }
        }
        self.style_window(window, cx);
    }

    fn style_window(&self, window: &Window, cx: &mut Context<Self>) {
        platform::style_window(window, self.style);
        if let Some(surface) = &self.surface {
            surface.set_background(self.style.window, cx);
        }
    }

    /// What lies over the material, or replaces it.
    fn cover(&self) -> Background {
        match self.material {
            Material::Opaque => self.style.color,
            Material::Vibrancy | Material::Mica => self.style.color.opacity(COLOR_OPACITY),
        }
    }
}

impl Render for Backdrop {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let cover = div()
            .absolute()
            .inset_0()
            .rounded(self.style.corner_radius)
            .bg(self.cover());
        div()
            .size_full()
            .rounded(self.style.corner_radius)
            .children(self.surface.clone())
            .child(cover)
    }
}
