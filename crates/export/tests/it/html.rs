use css::Color;
use export::{Canceller, Replacement, Run, Shown, html, read_page};
use pretty_assertions::assert_eq;
use theme::TextLook;

const PNG: &[u8] = &[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];

/// What the page shows below its title. The vault has one picture, `sea.png`.
fn body(note: &str) -> String {
    let mut picture = |name: &str| (name == "sea.png").then(|| PNG.to_vec());
    let page = read_page("Trip", note, &[], &Default::default(), &mut picture).unwrap();
    let html = html(&page, &Canceller::default());
    let (_, body) = html.split_once("<h1>Trip</h1>\n").unwrap();
    body.split_once("</main>").unwrap().0.to_owned()
}

#[test]
fn text_of_a_note_is_never_markup() {
    assert_eq!(
        body("a &lt;b&gt; `<i>` 1 < 2 & \\<u>"),
        "<p>a &lt;b&gt; <code>&lt;i&gt;</code> 1 &lt; 2 &amp; &lt;u&gt;</p>\n"
    );
    let page = read_page(
        "</title><script>",
        "",
        &[],
        &Default::default(),
        &mut |_| None,
    )
    .unwrap();
    assert!(!html(&page, &Canceller::default()).contains("<script"));
}

#[test]
fn raw_html_keeps_words_and_plain_looks() {
    assert_eq!(
        body("H<sub onclick=\"x()\">2</sub>O <b>bold <a href=\"javascript:x()\">and</a>"),
        "<p>H<sub>2</sub>O <strong>bold and</strong></p>\n"
    );
    assert_eq!(
        body("<div onload='>'>One<p>Two &amp; <u>three</u></div>"),
        "<p>One</p>\n<p>Two &amp; <u>three</u></p>\n"
    );
}

#[test]
fn scripts_and_styles_go_with_their_content() {
    assert_eq!(body("a <script>steal()</script>b"), "<p>a b</p>\n");
    assert_eq!(body("<style>p > a {}</style>\n\nb"), "<p>b</p>\n");
    assert_eq!(
        body("<div><script>if (a < b) { '<p>' }</script>c</div>"),
        "<p>c</p>\n"
    );
}

#[test]
fn links_lead_to_the_web_or_into_the_page() {
    assert_eq!(
        body("[a](https://a.example/?q=\"x\") [b](JavaScript:x) [c](file:///etc) [[Other|d]]"),
        "<p><a href=\"https://a.example/?q=&quot;x&quot;\" rel=\"noreferrer\">a</a> \
         <span class=\"note-link\">b</span> <span class=\"note-link\">c</span> \
         <span class=\"note-link\">d</span></p>\n"
    );
    let page = body("## A *b*\n\n## A b\n\n[[#A b]] [x](#a-b)");
    assert!(page.contains("<h2 id=\"a-b\">A <em>b</em></h2>\n<h2 id=\"a-b-2\">"));
    assert_eq!(page.matches("<a href=\"#a-b\"").count(), 2);
}

#[test]
fn pictures_are_in_the_file_and_none_comes_from_the_web() {
    assert_eq!(
        body("![[sea.png|300]] ![Far](https://a.example/b.png) ![[gone.png]] ![[Note]]"),
        "<p><img src=\"data:image/png;base64,iVBORw0KGgo=\" alt=\"\" width=\"300\"> \
         <a href=\"https://a.example/b.png\" rel=\"noreferrer\">Far</a> \
         <span class=\"embed\">gone.png</span> <span class=\"embed\">Note</span></p>\n"
    );
}

#[test]
fn code_over_two_lines_or_with_a_pipe_in_a_table_stays_whole() {
    assert_eq!(
        body("> `a\n> b`"),
        "<blockquote>\n<p><code>a\nb</code></p>\n</blockquote>\n"
    );
    assert!(body("| a |\n| - |\n| `x\\|y` |").contains("<code>x|y</code>"));
}

#[test]
fn diagrams_and_drawings_are_pictures_and_no_drawing_shows_its_source() {
    let drawing = r##"{"schema":"pitaya.drawing","version":1,"engine":"excalidraw","id":"a","title":"Plan","updatedAt":"","scene":{"elements":[{"id":"r","type":"rectangle","x":0,"y":0,"width":200,"height":60}],"appState":{},"files":{}}}"##;
    let page = body(&format!(
        "```mermaid\nflowchart TD\nA --> B\n```\n\n> ```pitaya-draw\n> {drawing}\n> ```"
    ));
    assert_eq!(page.matches("<img src=\"data:image/svg+xml;").count(), 2);
    assert!(page.contains("alt=\"Mermaid diagram\"") && page.contains("alt=\"Plan\""));
    assert_eq!(
        body("```mermaid\nflowchart TD\nA[[\n```\n\n```pitaya-draw\n{\"secret\": 1}\n```"),
        "<pre><code>flowchart TD\nA[[</code></pre>\n<p><span class=\"embed\">Drawing</span></p>\n"
    );
    let old = include_str!("../../../drawing/tests/files/right-angles.json").trim();
    let page = body(&format!("```cortex-draw\n{old}\n```"));
    assert!(
        page.contains("alt=\"Arrows\"") && !page.contains("cortex"),
        "{page}"
    );
}

#[test]
fn a_page_shows_replacements_where_the_note_has_plain_text() {
    let note = "a -> **b <- c** [^1]\n\n[^1]: d --> e";
    let replacement = |from: &str, text: &str| {
        let start = note.find(from).unwrap();
        Replacement {
            range: start..start + from.len(),
            shown: Shown::Text(text.to_owned()),
        }
    };
    let replacements = [
        Replacement {
            range: 0..1,
            shown: Shown::Look(TextLook {
                color: Some(Color::BLACK),
                weight: Some(600.),
                ..TextLook::default()
            }),
        },
        replacement("->", "→"),
        replacement("<-", "←"),
        replacement("-->", "<b>"),
    ];
    let page = read_page(
        "Trip",
        note,
        &replacements,
        &Default::default(),
        &mut |_| None,
    )
    .unwrap();
    let html = html(&page, &Canceller::default());
    assert!(
        html.contains(
            "<span style=\"color: #000000; font-weight: 600\">a</span> → <strong>b ← c</strong>"
        ),
        "{html}"
    );
    assert!(html.contains("d &lt;b&gt; e"), "{html}");
}

#[test]
fn a_diagram_and_a_drawing_lead_only_to_the_web() {
    let drawing = r##"{"schema":"pitaya.drawing","version":1,"engine":"excalidraw","id":"a","title":"Plan","updatedAt":"","scene":{"elements":[{"id":"r","type":"rectangle","x":0,"y":0,"width":200,"height":60,"link":"https://example.org/?a=\"><script>"},{"id":"s","type":"rectangle","x":0,"y":90,"width":200,"height":60,"link":"[[Secret]]"},{"id":"t","type":"rectangle","x":0,"y":200,"width":200,"height":60,"link":"javascript:alert(1)"}],"appState":{},"files":{}}}"##;
    let page = body(&format!(
        "```mermaid\nflowchart TD\nA --> B\nclick A \"https://example.org/a\"\nclick B \"file:///etc/passwd\"\n```\n\n```pitaya-draw\n{drawing}\n```"
    ));
    let links: Vec<_> = page.split("<a href=\"").skip(1).collect();
    let links = links.iter().map(|link| link.split_once('"').unwrap().0);
    assert_eq!(
        links.collect::<Vec<_>>(),
        [
            "https://example.org/a",
            "https://example.org/?a=&quot;&gt;&lt;script&gt;"
        ]
    );
}

#[test]
fn a_link_of_a_plugin_leads_only_where_a_page_may() {
    let note = "a b [c](https://i.example)";
    let run = |text: &str, href: &str| Replacement {
        range: note.find(text).unwrap()..note.find(text).unwrap() + 1,
        shown: Shown::Runs(vec![Run {
            text: text.to_uppercase(),
            look: TextLook::default(),
            href: Some(href.to_owned()),
            is_code: true,
        }]),
    };
    let address = "https://p.example";
    let replacements = [
        run("a", address),
        run("b", "javascript:alert(1)"),
        run("c", address),
    ];
    let page = read_page(
        "Trip",
        note,
        &replacements,
        &Default::default(),
        &mut |_| None,
    );
    let html = html(&page.unwrap(), &Canceller::default());
    assert!(
        html.contains(
            "<a href=\"https://p.example\" rel=\"noreferrer\"><code>A</code></a> <code>B</code> \
             <a href=\"https://i.example\" rel=\"noreferrer\"><code>C</code></a>"
        ),
        "{html}"
    );
}
