use async_channel::Sender;
use gpui::Window;
use windows::Win32::Foundation::COLORREF;
use windows::Win32::UI::Controls::Dialogs::{
    CC_ANYCOLOR, CC_FULLOPEN, CC_RGBINIT, CHOOSECOLORW, ChooseColorW,
};

use super::message_loop::{handle, on_message_loop};

const WHITE: COLORREF = COLORREF(0x00ff_ffff);

pub(crate) struct ColorPanel {
    colors: Sender<[u8; 3]>,
}

pub(crate) fn show_color_panel(
    [red, green, blue]: [u8; 3],
    colors: Sender<[u8; 3]>,
    window: &Window,
) -> Option<ColorPanel> {
    let owner = handle(window)?;
    let panel = ColorPanel {
        colors: colors.clone(),
    };
    on_message_loop(move || {
        if colors.is_closed() {
            return;
        }
        let mut own = [WHITE; 16];
        let mut dialog = CHOOSECOLORW {
            lStructSize: size_of::<CHOOSECOLORW>() as u32,
            hwndOwner: owner,
            rgbResult: COLORREF(u32::from_le_bytes([red, green, blue, 0])),
            lpCustColors: own.as_mut_ptr(),
            Flags: CC_RGBINIT | CC_FULLOPEN | CC_ANYCOLOR,
            ..CHOOSECOLORW::default()
        };
        // SAFETY: The structure is complete, and `own` has the 16 colors that the dialog wants. Both
        // outlive the call, which fails for a window that has closed since.
        if unsafe { ChooseColorW(&mut dialog) }.as_bool() {
            let [red, green, blue, _] = dialog.rgbResult.0.to_le_bytes();
            colors.try_send([red, green, blue]).ok();
        }
        colors.close();
    });
    Some(panel)
}

impl Drop for ColorPanel {
    fn drop(&mut self) {
        self.colors.close();
    }
}
