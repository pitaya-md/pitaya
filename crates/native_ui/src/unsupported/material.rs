use gpui::{App, NativeView, Window};

use crate::{BackdropStyle, Material};

pub(crate) fn style_window(_: &Window, _: BackdropStyle) {}

pub(crate) fn surface(
    _: Material,
    _: &mut Window,
    _: &mut App,
) -> anyhow::Result<Option<NativeView>> {
    Ok(None)
}
