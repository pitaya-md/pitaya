use icon_files::{IconError, IconFile, MOST_BYTES};

fn read(shapes: &str) -> Result<IconFile, IconError> {
    let svg =
        format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 12">{shapes}</svg>"#);
    IconFile::read(svg.as_bytes())
}

#[test]
fn an_icon_that_shows_nothing_or_too_much_is_refused() {
    let square = r#"<path d="M0 0h9v9H0z"/>"#;
    let refused = [
        ("", IconError::Empty),
        (r#"<path d="M0 0h9v9H0z" fill="none"/>"#, IconError::Empty),
        (r#"<path d="M0 0h9v9H0z" opacity="0"/>"#, IconError::Empty),
        (r#"<path d="M90 0h9v9h-9z"/>"#, IconError::Empty),
        (
            r#"<image href="/etc/hostname" width="9" height="9"/>"#,
            IconError::NotOnlyShapes,
        ),
        ("<text>words</text>", IconError::NotOnlyShapes),
        ("<path", IconError::Broken),
    ];
    for (shapes, error) in refused {
        assert_eq!(read(shapes), Err(error), "{shapes}");
    }
    let many = square.repeat(MOST_BYTES / square.len() - 10);
    assert_eq!(read(&many), Err(IconError::Broken));
    assert_eq!(read(&" ".repeat(MOST_BYTES)), Err(IconError::TooLarge));

    // Each group holds the one before it twice.
    let mut doubled = format!(r#"<defs><g id="a0">{square}</g>"#);
    for step in 1..40 {
        let before = step - 1;
        let part = format!(r##"<use href="#a{before}"/>"##).repeat(2);
        doubled += &format!(r#"<g id="a{step}">{part}</g>"#);
    }
    doubled += r##"</defs><use href="#a39"/>"##;
    assert_eq!(read(&doubled), Err(IconError::Broken));
}
