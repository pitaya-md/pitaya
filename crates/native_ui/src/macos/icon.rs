use std::{cell::RefCell, collections::HashMap, ptr, slice, sync::Arc};

use gpui::SvgRenderer;
use icons::IconName;
use objc2::{AllocAnyThread, rc::Retained};
use objc2_app_kit::{NSBitmapImageRep, NSDeviceRGBColorSpace, NSImage};
use objc2_foundation::NSSize;

const SIDE: f64 = 16.0;
/// Enough pixels for the densest screens.
const SCALE: f32 = 2.0;
const CHANNELS: usize = 4;

thread_local! {
    static IMAGES: RefCell<HashMap<IconName, Retained<NSImage>>> = RefCell::default();
}

/// An image that AppKit draws in the color of what is around it.
pub(crate) fn icon_image(icon: IconName) -> Option<Retained<NSImage>> {
    IMAGES.with_borrow_mut(|images| {
        if let Some(image) = images.get(&icon) {
            return Some(image.clone());
        }
        let image = draw(icon)?;
        images.insert(icon, image.clone());
        Some(image)
    })
}

fn draw(icon: IconName) -> Option<Retained<NSImage>> {
    let renderer = SvgRenderer::new(Arc::new(()));
    let drawn = match renderer.render_single_frame(icon.svg().as_bytes(), SCALE) {
        Ok(drawn) => drawn,
        Err(error) => {
            log::error!("could not draw the icon {icon:?}: {error}");
            return None;
        }
    };
    let size = drawn.size(0);
    let (width, height) = (size.width.0 as usize, size.height.0 as usize);
    let pixels = drawn.as_bytes(0)?;
    let row = width * CHANNELS;
    // SAFETY: A null pointer has the bitmap allocate its own planes.
    let bitmap = unsafe {
        NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
            NSBitmapImageRep::alloc(),
            ptr::null_mut(),
            width as isize,
            height as isize,
            8,
            CHANNELS as isize,
            true,
            false,
            NSDeviceRGBColorSpace,
            row as isize,
            32,
        )
    }?;
    let data = bitmap.bitmapData();
    if data.is_null() || pixels.len() != row * height {
        return None;
    }
    // SAFETY: The bitmap is alive and has `height` rows of `row` bytes, as it was asked to. Only its
    // opacity counts, and black is the same in every order of colors.
    unsafe { slice::from_raw_parts_mut(data, pixels.len()) }.copy_from_slice(pixels);
    let size = NSSize::new(SIDE, SIDE);
    bitmap.setSize(size);
    let image = NSImage::initWithSize(NSImage::alloc(), size);
    image.addRepresentation(&bitmap);
    image.setTemplate(true);
    Some(image)
}
