use markdown::{
    Alignment, Block, BlockKind, Document, Fold, Inline, InlineKind, Section, Subpath, WikiLinkKind,
};
use pretty_assertions::assert_eq;

fn parse(source: &str) -> Document {
    Document::parse(source).expect("source fits")
}

/// The text that stays visible when a preview hides every marker.
fn preview(source: &str) -> String {
    let document = parse(source);
    let mut hidden = vec![false; source.len()];
    for section in document.sections() {
        for block in section.blocks() {
            section.visit_markers(block, &mut |section, marker| {
                hidden[section.resolve(marker.span)].fill(true);
            });
        }
    }
    let visible = source
        .bytes()
        .zip(hidden)
        .filter(|(_, hidden)| !hidden)
        .map(|(byte, _)| byte)
        .collect();
    String::from_utf8(visible).expect("markers end on character boundaries")
}

/// Every inline element with the name of its kind, parents first.
fn inlines(source: &str) -> Vec<(&'static str, &str)> {
    let document = parse(source);
    let mut found = Vec::new();
    for section in document.sections() {
        for block in section.blocks() {
            visit_block(section, block, &mut |section, inline| {
                found.push((
                    kind_name(&inline.kind),
                    &source[section.resolve(inline.span)],
                ));
            });
        }
    }
    found
}

fn visit_block(section: Section, block: &Block, visit: &mut impl FnMut(Section, &Inline)) {
    for inline in block.inlines() {
        visit_inline(inline, &mut |inline| visit(section, inline));
    }
    for (section, child) in section.children(block) {
        visit_block(section, child, visit);
    }
}

fn visit_inline(inline: &Inline, visit: &mut impl FnMut(&Inline)) {
    if inline.kind != InlineKind::Text {
        visit(inline);
    }
    for child in inline.kind.children() {
        visit_inline(child, visit);
    }
}

fn kind_name(kind: &InlineKind) -> &'static str {
    match kind {
        InlineKind::Text => "text",
        InlineKind::Escape => "escape",
        InlineKind::Entity => "entity",
        InlineKind::SoftBreak => "soft break",
        InlineKind::HardBreak => "hard break",
        InlineKind::Code(_) => "code",
        InlineKind::Math(_) => "math",
        InlineKind::Comment(_) => "comment",
        InlineKind::Emphasis(_) => "emphasis",
        InlineKind::Strong(_) => "strong",
        InlineKind::Strikethrough(_) => "strikethrough",
        InlineKind::Highlight(_) => "highlight",
        InlineKind::Link(_) => "link",
        InlineKind::Image(_) => "image",
        InlineKind::Autolink(_) => "autolink",
        InlineKind::WikiLink(_) => "wikilink",
        InlineKind::Tag => "tag",
        InlineKind::FootnoteReference { .. } => "footnote reference",
        InlineKind::InlineFootnote(_) => "inline footnote",
        InlineKind::Html => "html",
        InlineKind::BlockId { .. } => "block id",
    }
}

fn block_kinds(source: &str) -> Vec<&'static str> {
    parse(source)
        .sections()
        .flat_map(|section| section.blocks())
        .map(|block| match block.kind {
            BlockKind::Paragraph(_) => "paragraph",
            BlockKind::Heading(_) => "heading",
            BlockKind::ThematicBreak => "thematic break",
            BlockKind::Code(_) => "code",
            BlockKind::Html(_) => "html",
            BlockKind::Math(_) => "math",
            BlockKind::Comment(_) => "comment",
            BlockKind::Quote(_) => "quote",
            BlockKind::List(_) => "list",
            BlockKind::Table(_) => "table",
            BlockKind::LinkDefinition(_) => "link definition",
            BlockKind::FootnoteDefinition(_) => "footnote definition",
            BlockKind::Conflict(_) => "conflict",
        })
        .collect()
}

#[test]
fn markers_cover_exactly_the_syntax() {
    for (source, visible) in [
        ("## Title ##", "Title"),
        (
            "**bold** *it* ***both*** ~~gone~~ ==lit==",
            "bold it both gone lit",
        ),
        ("`code` ``a ` b`` `` `x` ``", "code a ` b `x`"),
        ("[text](/url \"title\") ![alt](img.png)", "text alt"),
        ("[[Note]] ![[image.png]] @[[Ana]]", "Note image.png Ana"),
        ("$x^2$ and \\(y\\)", "x^2 and y"),
        ("a \\* b #tag", "a * b tag"),
        ("<https://a.b>", "https://a.b"),
        ("text ^block-id", "text"),
        ("> quote\n> more", "quote\nmore"),
        ("> [!note]- Title\n> body", "Title\nbody"),
        ("```rust\nfn main() {}\n```", "\nfn main() {}\n"),
        ("$$\nx\n$$", "\nx\n"),
        ("%%\nhidden\n%%", "\nhidden\n"),
        ("> **a\n> b**", "a\nb"),
        ("Título ==é== **ü**", "Título é ü"),
    ] {
        assert_eq!(preview(source), visible, "for {source:?}");
    }
}

#[test]
fn a_conflict_holds_two_versions_and_is_only_that_in_the_text() {
    let conflict = "- a\n<<<<<<< LOCAL\nTitle\n=======\n```\nb\n>>>>>>> REMOTE\n- c";
    assert_eq!(block_kinds(conflict), ["list", "conflict", "list"]);
    let document = parse(conflict);
    let blocks = document.sections().flat_map(|section| section.blocks());
    let sides = blocks.filter_map(|block| match &block.kind {
        BlockKind::Conflict(conflict) => Some(conflict.sides()),
        _ => None,
    });
    let sides: Vec<_> = sides.collect();
    let [([local], [remote])] = sides.as_slice() else {
        panic!("each side has one block: {sides:?}");
    };
    assert!(matches!(local.kind, BlockKind::Paragraph(_)), "{local:?}");
    assert!(matches!(remote.kind, BlockKind::Code(_)), "{remote:?}");

    let properties = "<<<<<<< LOCAL\n---\na: 1\n---\nx\n=======\ny\n>>>>>>> REMOTE\n";
    assert_eq!(preview(properties), "\n---\na: 1\n---\nx\n\ny\n\n");

    for (source, kinds) in [
        (
            "```\n<<<<<<< LOCAL\na\n=======\nb\n>>>>>>> REMOTE\n```",
            vec!["code"],
        ),
        ("Title\n=======\n", vec!["heading"]),
        ("<<<<<<< LOCAL\ntext", vec!["paragraph"]),
    ] {
        assert_eq!(block_kinds(source), kinds, "for {source:?}");
    }
}

#[test]
fn verbatim_spans_hide_other_syntax() {
    assert_eq!(inlines("`**a** #b [[c]]`"), [("code", "`**a** #b [[c]]`")]);
    assert_eq!(inlines("$a_1 * b_1 * c$"), [("math", "$a_1 * b_1 * c$")]);
    assert_eq!(inlines("%%**a** #b%%"), [("comment", "%%**a** #b%%")]);
}

#[test]
fn money_is_not_math() {
    assert_eq!(inlines("Price is $20 and $30 today."), []);
    assert_eq!(inlines("a$b$ $ c$ $d $"), []);
    assert_eq!(
        inlines("\\$x$ and $x\\$"),
        [("escape", "\\$"), ("escape", "\\$")]
    );
}

#[test]
fn wikilinks_have_a_target_a_subpath_and_an_alias() {
    let parts = |source: &str| {
        let document = parse(source);
        let section = document.sections().next().expect("a section");
        let inline = section.blocks()[0].inlines().next().expect("an inline");
        let InlineKind::WikiLink(link) = &inline.kind else {
            panic!("expected a wikilink in {source:?}");
        };
        let text = |span| source[section.resolve(span)].to_owned();
        let subpath = link.subpath.map(|subpath| match subpath {
            Subpath::Heading(span) => format!("heading {}", text(span)),
            Subpath::Block(span) => format!("block {}", text(span)),
        });
        (link.kind, text(link.target), subpath, link.alias.map(text))
    };
    let owned = |text: &str| Some(text.to_owned());
    assert_eq!(
        parts("[[ A ]]"),
        (WikiLinkKind::Link, "A".into(), None, None)
    );
    assert_eq!(
        parts("[[A#H#Sub|x]]"),
        (
            WikiLinkKind::Link,
            "A".into(),
            owned("heading H#Sub"),
            owned("x")
        )
    );
    assert_eq!(
        parts("![[A#^id]]"),
        (WikiLinkKind::Embed, "A".into(), owned("block id"), None)
    );
    assert_eq!(
        parts("[[#H]]"),
        (WikiLinkKind::Link, "".into(), owned("heading H"), None)
    );
    assert_eq!(
        parts("@[[Ana]]"),
        (WikiLinkKind::Mention, "Ana".into(), None, None)
    );
    assert_eq!(inlines("[[]] [[ ]] [[a\nb]]"), [("soft break", "\n")]);
}

#[test]
fn callouts_have_a_type_a_fold_and_a_title() {
    let callout = |source: &str| {
        let document = parse(source);
        let section = document.sections().next().expect("a section");
        let BlockKind::Quote(quote) = &section.blocks()[0].kind else {
            panic!("expected a quote in {source:?}");
        };
        let callout = quote.callout.as_ref()?;
        let title: String = callout
            .title
            .iter()
            .map(|inline| &source[section.resolve(inline.span)])
            .collect();
        let kind = source[section.resolve(callout.kind)].to_owned();
        Some((kind, callout.fold, title, quote.children.len()))
    };
    assert_eq!(
        callout("> [!tip]"),
        Some(("tip".into(), None, "".into(), 0))
    );
    assert_eq!(
        callout("> [!warning]- **Custom** title\n> body\n>\n> - item"),
        Some((
            "warning".into(),
            Some(Fold::Collapsed),
            "**Custom** title".into(),
            2
        ))
    );
    assert_eq!(
        callout("> [!a-b]+\nlazy"),
        Some(("a-b".into(), Some(Fold::Expanded), "".into(), 1))
    );
    assert_eq!(
        callout("> [!note] T\n> | a |\n> | - |"),
        Some(("note".into(), None, "T".into(), 1))
    );
    let callout_in_list = |source: &str| {
        let document = parse(source);
        document.sections().any(|section| {
            section.children(&section.blocks()[0]).any(
                |(_, block)| matches!(&block.kind, BlockKind::Quote(quote) if quote.callout.is_some()),
            )
        })
    };
    assert_eq!(callout("> text\n> [!tip]"), None);
    assert_eq!(callout("> [!]"), None);
    assert_eq!(
        inlines("> > [!tip] #nested"),
        [("tag", "#nested")],
        "a nested quote keeps its marker as text"
    );
    assert_eq!(preview("> > [!tip] nested"), "[!tip] nested");
    assert!(callout_in_list("- > [!tip] in a list"));
}

#[test]
fn tables_keep_wikilink_aliases_and_escaped_pipes_in_their_cell() {
    let source = "| a | b |\n| :-- | --: |\n| [[N|x]] | `p \\| q` |\n| only |";
    let document = parse(source);
    let section = document.sections().next().expect("a section");
    let BlockKind::Table(table) = &section.blocks()[0].kind else {
        panic!("expected a table");
    };
    assert_eq!(table.alignments, [Alignment::Left, Alignment::Right]);
    let cells: Vec<Vec<_>> = table
        .rows
        .iter()
        .map(|row| {
            row.cells
                .iter()
                .map(|cell| source[section.resolve(cell.span)].trim())
                .collect()
        })
        .collect();
    assert_eq!(cells, [vec!["[[N|x]]", "`p \\| q`"], vec!["only"]]);
    let InlineKind::Code(code) = &table.rows[0].cells[1].content[0].kind else {
        panic!("expected code");
    };
    let content: String = code
        .content
        .iter()
        .map(|span| &source[section.resolve(*span)])
        .collect();
    assert_eq!(content, "p | q");
    assert_eq!(block_kinds("a | b\n- | - | -"), ["paragraph", "list"]);
}

#[test]
fn footnotes_need_a_definition() {
    let source = "a[^1] b[^2] c^[inline *note*]\n\n[^1]: text\n\n    more";
    assert_eq!(
        inlines(source),
        [
            ("footnote reference", "[^1]"),
            ("inline footnote", "^[inline *note*]"),
            ("emphasis", "*note*"),
        ]
    );
    assert_eq!(block_kinds(source), ["paragraph", "footnote definition"]);
}

#[test]
fn bare_urls_are_links_outside_link_text() {
    assert_eq!(
        inlines("see https://a.b/c?d=(e)). www.x.y, a_b@c.d and (http://localhost:80/)"),
        [
            ("autolink", "https://a.b/c?d=(e)"),
            ("autolink", "www.x.y"),
            ("autolink", "a_b@c.d"),
            ("autolink", "http://localhost:80/"),
        ]
    );
    assert_eq!(
        inlines("==https://a.b/c=="),
        [("highlight", "==https://a.b/c==")]
    );
    assert_eq!(
        inlines("[https://a.b](https://a.b)"),
        [("link", "[https://a.b](https://a.b)")]
    );
    assert_eq!(
        inlines(
            "[see https://a.b/x](/u) [www.x.y][r] [https://a.b/x]. [[N]]https://a.b\n\n[r]: /u"
        ),
        [
            ("link", "[see https://a.b/x](/u)"),
            ("link", "[www.x.y][r]"),
            ("autolink", "https://a.b/x"),
            ("wikilink", "[[N]]"),
            ("autolink", "https://a.b"),
        ]
    );
}

#[test]
fn tags_follow_the_boundary_rule() {
    assert_eq!(
        inlines("#a (#b) x#c [l](#d) *#e* `f`#g"),
        [
            ("tag", "#a"),
            ("tag", "#b"),
            ("link", "[l](#d)"),
            ("emphasis", "*#e*"),
            ("tag", "#e"),
            ("code", "`f`"),
            ("tag", "#g"),
        ]
    );
}

#[test]
fn block_ids_name_their_block_or_the_one_before() {
    let source = "para ^a\n\n- item ^b\n- [ ] task ^c\n\n^list\n\n| t |\n| - |\n\n^table\n";
    let document = parse(source);
    let ids: Vec<_> = document
        .block_ids()
        .map(|id| (&source[id.id], &source[id.target]))
        .collect();
    assert_eq!(
        ids,
        [
            ("a", "para ^a"),
            ("b", "- item ^b"),
            ("c", "- [ ] task ^c"),
            ("list", "- item ^b\n- [ ] task ^c"),
            ("table", "| t |\n| - |"),
        ]
    );
}

#[test]
fn frontmatter_errors_carry_a_location() {
    let source = "---\nnome: é\nbroken: [a\n---\nBody";
    let document = parse(source);
    let frontmatter = document.frontmatter().expect("frontmatter");
    let error = frontmatter.properties().expect_err("an unclosed list");
    assert!(error.line >= 3, "{error}");
    assert!(
        error.offset >= source.find("broken").expect("the key"),
        "{error}"
    );
    assert_eq!(&source[frontmatter.yaml_range()], "nome: é\nbroken: [a\n");
    assert_eq!(&source[frontmatter.range().end..], "Body");

    let duplicate = parse("---\na: 1\n  \nb: 2\na: 3\n---\n");
    let error = duplicate
        .frontmatter()
        .and_then(|frontmatter| frontmatter.properties().err())
        .expect("a duplicate key");
    assert_eq!((error.line, error.column, error.offset), (5, 1, 17));
}

#[test]
fn an_alias_bomb_is_an_error() {
    let mut source = "---\na0: &a0 [x, x, x, x, x, x, x, x, x, x]\n".to_owned();
    for level in 1..12 {
        let alias = format!("*a{}", level - 1);
        source.push_str(&format!(
            "a{level}: &a{level} [{}]\n",
            vec![alias; 10].join(", ")
        ));
    }
    source.push_str("---\n");
    let document = parse(&source);
    let frontmatter = document.frontmatter().expect("frontmatter");
    frontmatter.properties().expect_err("too many values");
}
