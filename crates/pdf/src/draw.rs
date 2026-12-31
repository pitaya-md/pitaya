use crate::{fonts::Fonts, page::PixelSize};
use hayro::{
    PixmapSettings, RenderCache, RenderSettings, hayro_interpret::InterpreterSettings,
    hayro_syntax::page::Page, render, vello_cpu::color::palette::css::WHITE,
};

/// Draws the pages of one file, with what they share.
pub(crate) struct Drawer<'a> {
    cache: RenderCache<'a>,
    pub settings: InterpreterSettings,
}

impl<'a> Drawer<'a> {
    pub fn new(fonts: &Fonts) -> Self {
        Self {
            cache: RenderCache::new(),
            settings: InterpreterSettings {
                font_resolver: fonts.resolver(),
                ..InterpreterSettings::default()
            },
        }
    }

    /// The picture of a page on white, with blue, green, red and alpha for each pixel.
    pub fn draw(&self, page: &'a Page<'a>, size: PixelSize) -> Vec<u8> {
        let (width, height) = page.render_dimensions();
        // The size is cut off to whole pixels, so half a pixel more makes it the one that is asked.
        let scale = |pixels: u16, points: f32| (f32::from(pixels) + 0.5) / points;
        let pixmap = render(
            page,
            &self.cache,
            &self.settings,
            &RenderSettings::default(),
            &PixmapSettings {
                x_scale: scale(size.width, width),
                y_scale: scale(size.height, height),
                bg_color: WHITE,
            },
        );
        let mut picture = pixmap.data_as_u8_slice().to_vec();
        for pixel in picture.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
        picture.resize(size.byte_len(), u8::MAX);
        picture
    }
}
