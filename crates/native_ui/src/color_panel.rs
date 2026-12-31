use async_channel::Receiver;
use gpui::Window;

use crate::platform;

/// The color panel of the system, open until the person closes it or this is dropped. The dialog of
/// Windows stays, and then nobody hears its answer.
pub struct ColorPanel {
    _native: platform::ColorPanel,
}

/// Opens the color panel of the system on an sRGB color. The channel has each color that the person
/// chooses, and closes with the panel.
///
/// The panel of macOS tells every color at once. The dialog of Windows tells the last one when the
/// person confirms it. Linux has none that every desktop shares, so this gives `None` there.
pub fn show_color_panel(
    color: [u8; 3],
    window: &Window,
) -> Option<(ColorPanel, Receiver<[u8; 3]>)> {
    let (sender, receiver) = async_channel::unbounded();
    let native = platform::show_color_panel(color, sender, window)?;
    Some((ColorPanel { _native: native }, receiver))
}
