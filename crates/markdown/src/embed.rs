const IMAGE_EXTENSIONS: &[&str] = &[
    "apng", "avif", "bmp", "gif", "jpeg", "jpg", "png", "svg", "tif", "tiff", "webp",
];

/// Whether a link target names a picture that a note can show.
pub fn is_image(target: &str) -> bool {
    target.rsplit_once('.').is_some_and(|(_, extension)| {
        IMAGE_EXTENSIONS
            .iter()
            .any(|known| known.eq_ignore_ascii_case(extension))
    })
}

/// Splits the label `text|300x200` of a picture into its text and size. A size may also stand
/// alone.
pub fn split_size(label: &str) -> (&str, Option<(u32, Option<u32>)>) {
    let (text, size) = label.rsplit_once('|').unwrap_or(("", label));
    let size = size.trim();
    let parsed = match size.split_once('x') {
        Some((width, height)) => width
            .parse()
            .ok()
            .zip(height.parse().ok())
            .map(|(width, height)| (width, Some(height))),
        None => size.parse().ok().map(|width| (width, None)),
    };
    match parsed {
        Some(size) => (text, Some(size)),
        None => (label, None),
    }
}
