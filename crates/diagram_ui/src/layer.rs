use std::{collections::HashSet, sync::Arc};

use gpui::{
    App, AppContext, Context, DevicePixels, IntoElement, ObjectFit, RenderImage, Styled,
    StyledImage, SvgRenderer, SvgSize, Task, img, size,
};
use large_stack::with_large_stack;
use ui::Camera;

/// Pictures larger than this do not fit on every graphics card.
const MOST_PIXELS: f64 = 8192.;

/// What a picture of a part of the canvas shows.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Shot {
    /// Which state of the content it is. Each one has another number.
    pub version: u64,
    pub area: [f64; 4],
    /// Pixels of the screen for each unit of the canvas.
    pub scale: f64,
    /// The elements that show, or those that do not, on the background.
    pub of: Of,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Of {
    Only(HashSet<String>),
    AllBut(HashSet<String>),
}

/// A picture that is painted in the background. The one before shows until it is ready.
#[derive(Default)]
pub(crate) struct Layer {
    shown: Option<(Shot, Option<Arc<RenderImage>>)>,
    task: Option<Task<()>>,
}

impl Shot {
    fn paint(&self, markup: &str, renderer: &SvgRenderer) -> Option<Arc<RenderImage>> {
        let [left, top, right, bottom] = self.area;
        let pixels = |length: f64| {
            let pixels = (length * self.scale).round().clamp(1., MOST_PIXELS);
            DevicePixels(pixels as i32)
        };
        let painted = with_large_stack("diagram", || {
            let svg = renderer.parse_svg(markup.as_bytes())?;
            let size = size(pixels(right - left), pixels(bottom - top));
            renderer.render_parsed(&svg, SvgSize::Size(size))
        })?;
        painted
            .inspect_err(|error| log::error!("a part of a picture cannot be painted: {error}"))
            .ok()
    }
}

impl Layer {
    pub fn shot(&self) -> Option<&Shot> {
        self.shown.as_ref().map(|(shot, _)| shot)
    }

    /// Stays with the area of the picture that shows, when that has all of `shown` in the same size.
    pub fn keep_area(&self, shot: &mut Shot, shown: [f64; 4]) {
        let same = self.shot().filter(|before| before.scale == shot.scale);
        if let Some([left, top, right, bottom]) = same.map(|before| before.area)
            && left <= shown[0]
            && top <= shown[1]
            && right >= shown[2]
            && bottom >= shown[3]
        {
            shot.area = [left, top, right, bottom];
        }
    }

    /// Paints a picture unless it is there. While another one is painted, nothing happens: the
    /// view asks again when that is done.
    pub fn want<V: 'static>(
        &mut self,
        shot: Shot,
        markup: impl FnOnce(&Shot) -> Option<String> + Send + 'static,
        layer: fn(&mut V) -> &mut Self,
        cx: &mut Context<V>,
    ) {
        if self.shot() == Some(&shot) || self.task.is_some() {
            return;
        }
        let renderer = cx.svg_renderer();
        let painted = cx.background_spawn(async move {
            let image = markup(&shot).and_then(|markup| shot.paint(&markup, &renderer));
            (shot, image)
        });
        self.task = Some(cx.spawn(async move |this, cx| {
            let painted = painted.await;
            this.update(cx, |this, cx| {
                let layer = layer(this);
                layer.clear(cx);
                layer.shown = Some(painted);
                cx.notify();
            })
            .ok();
        }));
    }

    pub fn clear(&mut self, cx: &mut App) {
        self.task = None;
        if let Some((_, Some(image))) = self.shown.take() {
            cx.drop_image(image, None);
        }
    }

    /// The picture at its place, also when the view has moved since.
    pub fn element(&self, camera: &Camera, scale_factor: f64) -> Option<impl IntoElement + use<>> {
        let (shot, image) = self.shown.as_ref()?;
        let [left, top, right, bottom] = shot.area;
        let snap = |length: gpui::Pixels| {
            gpui::px(((f64::from(length) * scale_factor).round() / scale_factor) as f32)
        };
        let from = camera.shown((left, top)).map(snap);
        let to = camera.shown((right, bottom));
        Some(
            img(image.clone()?)
                .absolute()
                .left(from.x)
                .top(from.y)
                .w(to.x - from.x)
                .h(to.y - from.y)
                .object_fit(ObjectFit::Fill),
        )
    }
}
