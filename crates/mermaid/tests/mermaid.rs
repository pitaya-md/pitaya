use mermaid::{Canceller, Error, Look, Svg};

fn look() -> Look {
    let color = |color: &str| color.to_owned();
    Look {
        is_dark: true,
        background: color("#1b1b1f"),
        surface: color("#26262c"),
        border: color("#44444d"),
        text: color("#e8e8ee"),
        muted: color("#9a9aa5"),
        error: color("#ff6b6b"),
        fills: vec![color("#2e3560")],
        strong: vec![color("#7480dd")],
        font_family: "sans-serif".into(),
    }
}

fn draw(source: &str) -> Result<Option<Svg>, Error> {
    mermaid::render(source, &look(), &Canceller::default(), |text, font| {
        Some(text.chars().count() as f64 * font.size / 2.)
    })
}

#[test]
fn everyday_diagrams_are_drawn() {
    for source in [
        "graph TD\nA[One<br/>two] -->|yes| B{Three}",
        "flowchart LR\nA[\"`**One**`\"] --> B\nclick B \"https://example.com\"",
        "---\nconfig:\n  layout: elk\n---\nflowchart TD\nA --> B",
        "sequenceDiagram\nA->>B: Hello\nNote over A,B: Both",
        "classDiagram\nclass Note { +String title }",
        "stateDiagram-v2\n[*] --> Open",
        "erDiagram\nA ||--o{ B : has",
        "gantt\ndateFormat YYYY-MM-DD\nsection S\nOne :a, 2026-01-01, 3d",
        "pie title Time\n\"Read\" : 3\n\"Write\" : 4",
        "mindmap\n  root\n    One",
        "gitGraph\ncommit\nbranch dev\ncommit",
        "timeline\n2026 : Rust",
        "architecture-beta\nservice db(database)[DB]",
    ] {
        let svg = draw(source).unwrap().unwrap();
        assert!(svg.width > 1. && svg.height > 1., "{source}");
        assert!(!svg.markup.contains("foreignObject"), "{source}");
    }
    assert!(draw(" \n").unwrap().is_none());
}

#[test]
fn a_diagram_cannot_reach_files_or_the_network() {
    for source in [
        "flowchart TD\nA@{ img: \"/etc/passwd\", label: \"x\", w: 9, h: 9 }",
        "flowchart TD\nA@{ img: \"https://example.com/a.png\", label: \"x\", w: 9, h: 9 }",
        "flowchart TD\nA --> B\nclick B \"https://example.com/a.png\"",
        "sequenceDiagram\nparticipant A\nlink A: Site @ https://example.com\nA->>A: Hello",
        "classDiagram\nclass A\nlink A \"https://example.com\"",
        "%%{init: {\"htmlLabels\": true, \"securityLevel\": \"loose\"}}%%\nflowchart TD\n\
         A[\"<img src='/etc/passwd'/>\"]",
        "%%{init: {\"themeCSS\": \"@import url(https://example.com/a.css);\"}}%%\nflowchart TD\nA",
    ] {
        let markup = draw(source).unwrap().unwrap().markup;
        for address in ["href=\"/", "href=\"h", "src=", "url(h", "url(/", "<script"] {
            let tags = markup.split('<').filter_map(|tag| tag.split('>').next());
            assert!(
                !tags.into_iter().any(|tag| tag.contains(address)),
                "{source}"
            );
        }
        assert!(!markup.contains("@import"), "{source}");
    }
}

#[test]
fn links_are_told_with_their_place_and_leave_the_picture() {
    let source = "flowchart LR\nA --> B --> C\n\
                  click A \"https://example.com/?a=1&b=2\"\nclick C \"Other note.md\"";
    let svg = draw(source).unwrap().unwrap();
    let [first, last] = &svg.links[..] else {
        panic!("{:?}", svg.links);
    };
    assert_eq!(first.address, "https://example.com/?a=1&b=2");
    assert_eq!(last.address, "Other note.md");
    assert!(first.area[0] < 0.1 && first.area[2] < last.area[0] && last.area[2] > 0.9);
    let all = [first, last].map(|link| link.area).concat();
    assert!(all.iter().all(|side| (-0.01..=1.01).contains(side)));
    assert!(!svg.markup.contains("example.com") && !svg.markup.contains("Other note"));

    let part = svg.part([10., 0., 30., 20.]).unwrap();
    assert!(part.contains(" 20 20\"") && !part.contains("example.com"));
    // Percentages in the picture count on its own area.
    let (_, whole) = svg.markup.split_once("<svg").unwrap();
    assert!(part.contains(whole));
}

#[test]
fn a_diagram_that_nobody_waits_for_ends_early() {
    let source = "flowchart TD\nA --> B";
    let canceller = Canceller::default();
    let handle = canceller.clone();
    let drawn = mermaid::render(source, &look(), &canceller, move |_, _| {
        handle.cancel();
        None
    });
    assert!(drawn.is_err());
}
