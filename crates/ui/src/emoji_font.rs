//! The font for emoji. macOS and Windows draw theirs. On Linux GPUI cannot draw the fonts of color
//! vectors that distributions have, and takes emoji from fonts without colors, so the app brings one.

use gpui::App;

#[cfg(target_os = "linux")]
pub const EMOJI_FONT: Option<&str> = Some("Pitaya Emoji");
#[cfg(not(target_os = "linux"))]
pub const EMOJI_FONT: Option<&str> = None;

/// Made by `assets/emoji.py`.
#[cfg(target_os = "linux")]
pub(crate) fn load(cx: &App) {
    let font = match wuff::decompress_woff2(include_bytes!("../assets/emoji.woff2")) {
        Ok(font) => font,
        Err(error) => return log::error!("the font for emoji is damaged: {error}"),
    };
    if let Err(error) = cx.text_system().add_fonts(vec![font.into()]) {
        log::error!("the font for emoji did not load: {error}");
    }
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn load(_: &App) {}
