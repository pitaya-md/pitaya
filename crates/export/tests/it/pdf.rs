use std::fs;

use export::{Canceller, pdf, read_page};

fn with_picture(bytes: &[u8]) -> Vec<u8> {
    let mut picture = |_: &str| Some(bytes.to_vec());
    let page = read_page(
        "Trip",
        "![[a.svg]] and words",
        &[],
        &Default::default(),
        &mut picture,
    )
    .unwrap();
    pdf(&page, &Canceller::default()).unwrap()
}

#[test]
fn an_svg_brings_no_file_of_the_device() {
    let secret = "<svg xmlns='http://www.w3.org/2000/svg' width='9' height='9'>\
        <rect width='9' height='9' fill='red'/></svg>";
    let folder = std::env::temp_dir().join(format!("pitaya-export-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("secret.svg"), secret).unwrap();
    let svg = |name: &str| {
        let path = folder.join(name);
        format!(
            "<svg xmlns='http://www.w3.org/2000/svg' width='9' height='9'>\
             <image href='{}' width='9' height='9'/></svg>",
            path.display()
        )
    };
    let there = with_picture(svg("secret.svg").as_bytes());
    let missing = with_picture(svg("absent.svg").as_bytes());
    fs::remove_dir_all(&folder).unwrap();
    assert!(there == missing, "the picture of the device is in the PDF");
}

#[test]
fn a_damaged_picture_does_not_stop_the_file() {
    let mut damaged = b"\x89PNG\r\n\x1a\n".to_vec();
    assert!(with_picture(&damaged).starts_with(b"%PDF-"));
    damaged.extend([0; 40]);
    assert!(with_picture(&damaged).starts_with(b"%PDF-"));
    assert!(with_picture(b"<svg xmlns='http://www.w3.org/2000/svg'><g>").starts_with(b"%PDF-"));
}

#[test]
fn a_diagram_leads_only_to_the_web() {
    let note = "```mermaid\nflowchart TD\nA --> B\nclick A \"https://example.org/a\"\nclick B \"file:///etc/passwd\"\n```";
    let page = read_page("Trip", note, &[], &Default::default(), &mut |_| None).unwrap();
    let file = pdf(&page, &Canceller::default()).unwrap();
    let count = |words: &[u8]| file.windows(words.len()).filter(|it| *it == words).count();
    assert_eq!(count(b"/URI(https://example.org/a)"), 1);
    assert_eq!(count(b"/URI("), 1);
}
