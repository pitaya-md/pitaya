#![allow(
    clippy::unwrap_used,
    reason = "helpers outside #[test] functions unwrap too"
)]

use std::{fs, path::Path};

use gpui::{AppContext, DevicePixels, Entity, Size, TestAppContext, size};
use image::{ImageFormat, Rgb, RgbImage};
use pretty_assertions::assert_eq;
use tempfile::TempDir;
use thumbnails::{Fit, Picture, PictureError, Place, Thumbnails};

const ROOM: Size<DevicePixels> = size(DevicePixels(100), DevicePixels(50));
const PLACE: Place = Place {
    size: ROOM,
    fit: Fit::Cover,
};
/// One copy for the app and one for the graphics chip.
const ONE: usize = 100 * 50 * 4 * 2;

fn paint(folder: &TempDir, name: &str, color: [u8; 3]) -> Picture {
    let location = folder.path().join(name);
    let photo = RgbImage::from_pixel(800, 600, Rgb(color));
    photo.save_with_format(&location, ImageFormat::Png).unwrap();
    picture(&location)
}

fn picture(location: &Path) -> Picture {
    let file = fs::metadata(location).unwrap();
    Picture {
        location: location.to_owned(),
        modified: file.modified().unwrap(),
        bytes: file.len(),
    }
}

fn show(thumbnails: &Entity<Thumbnails>, pictures: &[&Picture], cx: &mut TestAppContext) {
    let pictures: Vec<_> = pictures
        .iter()
        .map(|picture| ((*picture).clone(), PLACE))
        .collect();
    thumbnails.update(cx, |thumbnails, cx| thumbnails.show(pictures, cx));
    cx.run_until_parked();
}

#[gpui::test]
fn the_oldest_pictures_go_when_there_is_no_room(cx: &mut TestAppContext) {
    let folder = TempDir::new().unwrap();
    let [red, green, blue] = [("red", 0), ("green", 1), ("blue", 2)].map(|(name, channel)| {
        let mut color = [0; 3];
        color[channel] = 255;
        paint(&folder, name, color)
    });
    let thumbnails = cx.new(|cx| Thumbnails::new(2 * ONE, cx));
    show(&thumbnails, &[&red], cx);
    show(&thumbnails, &[&green], cx);
    show(&thumbnails, &[&red], cx);
    show(&thumbnails, &[&blue], cx);

    thumbnails.read_with(cx, |thumbnails, _| {
        assert_eq!(thumbnails.bytes(), 2 * ONE);
        assert!(thumbnails.image(&red.location).is_some());
        assert!(thumbnails.image(&green.location).is_none());
        assert_eq!(thumbnails.image(&blue.location).unwrap().size(0), ROOM);
    });
}

#[gpui::test]
fn a_picture_with_an_absurd_size_is_refused(cx: &mut TestAppContext) {
    let folder = TempDir::new().unwrap();
    let location = folder.path().join("bomb.bmp");
    let mut header = b"BM\0\0\0\0\0\0\0\0\x36\0\0\0\x28\0\0\0".to_vec();
    header.extend(60_000_u32.to_le_bytes());
    header.extend(60_000_u32.to_le_bytes());
    header.extend([1, 0, 24, 0]);
    header.extend([0; 24]);
    fs::write(&location, header).unwrap();

    let thumbnails = cx.new(|cx| Thumbnails::new(ONE, cx));
    show(&thumbnails, &[&picture(&location)], cx);
    thumbnails.read_with(cx, |thumbnails, _| {
        let problem = thumbnails.problem(&location).unwrap();
        assert!(matches!(problem, PictureError::TooLarge), "{problem}");
        assert_eq!(thumbnails.bytes(), 0);
    });
}
