use super::{mark, snapshot, try_run, unmark};
use markdown::{BlockKind, Document, ListKind, Section};
use note_text::commands::{
    Note, TextStyle, indent, insert_newline, outdent, toggle_heading, toggle_style, toggle_task,
};
use pretty_assertions::assert_eq;
use proptest::{prelude::*, sample::Index};
use text::{LineEnding, Selection, Selections};

#[derive(Clone, Debug)]
struct Item {
    text: &'static str,
    is_task: bool,
    children: Vec<Item>,
}

#[derive(Clone, Copy, Debug)]
struct Look {
    is_ordered: bool,
    /// `None` aligns nested items with the text of their parent.
    indentation: Option<&'static str>,
    line_break: &'static str,
    quote: &'static str,
}

fn item() -> impl Strategy<Value = Item> {
    let text = prop::sample::select(vec!["a", "b `c`", "é", "", "two words", "x\u{a0}y"]);
    let leaf = (text.clone(), any::<bool>()).prop_map(|(text, is_task)| Item {
        text,
        is_task,
        children: Vec::new(),
    });
    leaf.prop_recursive(3, 24, 4, move |inner| {
        let children = prop::collection::vec(inner, 0..4);
        (text.clone(), any::<bool>(), children).prop_map(|(text, is_task, children)| Item {
            text,
            is_task,
            children,
        })
    })
}

fn look() -> impl Strategy<Value = Look> {
    let indentation = prop::sample::select(vec![None, Some("\t"), Some("    ")]);
    let line_break = prop::sample::select(vec!["\n", "\r\n"]);
    let quote = prop::sample::select(vec!["", "", "> "]);
    (any::<bool>(), indentation, line_break, quote).prop_map(
        |(is_ordered, indentation, line_break, quote)| Look {
            is_ordered,
            // After `> ` a tab is only two columns wide.
            indentation: indentation.filter(|text| quote.is_empty() || *text != "\t"),
            line_break,
            quote,
        },
    )
}

fn write(items: &[Item], look: Look, prefix: &str, text: &mut String) {
    for (index, item) in items.iter().enumerate() {
        let marker = if look.is_ordered {
            format!("{}. ", index + 1)
        } else {
            "- ".to_owned()
        };
        let task = if item.is_task { "[ ] " } else { "" };
        let line = format!(
            "{}{prefix}{marker}{task}{}{}",
            look.quote, item.text, look.line_break
        );
        text.push_str(&line);
        let nested = look
            .indentation
            .map_or_else(|| " ".repeat(marker.len()), str::to_owned);
        write(&item.children, look, &(prefix.to_owned() + &nested), text);
    }
}

fn list() -> impl Strategy<Value = String> {
    (prop::collection::vec(item(), 1..5), look()).prop_map(|(items, look)| {
        let mut text = String::new();
        write(&items, look, "", &mut text);
        text
    })
}

fn boundary(text: &str, index: Index) -> usize {
    let mut offset = index.index(text.len() + 1);
    while !text.is_char_boundary(offset) || text[..offset].ends_with('\r') {
        offset -= 1;
    }
    offset
}

fn selected(text: &str, anchor: Index, head: Index) -> String {
    let selection = Selection::new(boundary(text, anchor), boundary(text, head));
    mark(text, &Selections::single(selection))
}

/// The number of items, after checking that ordered lists count from their first item on.
fn count_items(source: &str) -> usize {
    fn count(source: &str, section: Section, block: &markdown::Block) -> usize {
        let mut items = 0;
        if let BlockKind::List(list) = &block.kind {
            let markers: Vec<_> = section
                .items(list)
                .map(|(section, item)| source[section.resolve(item.marker)].to_owned())
                .collect();
            items = markers.len();
            if let ListKind::Ordered { start } = list.kind {
                let numbers: Vec<_> = (start..).take(items).map(|n| format!("{n}.")).collect();
                assert_eq!(markers, numbers, "in {source:?}");
            }
        }
        let children = section.children(block);
        items
            + children
                .map(|(section, child)| count(source, section, child))
                .sum::<usize>()
    }
    let document = Document::parse(source).expect("the source fits");
    document
        .sections()
        .flat_map(|section| section.blocks().iter().map(move |block| (section, block)))
        .map(|(section, block)| count(source, section, block))
        .sum()
}

fn plain(marked: &str) -> String {
    unmark(marked).0
}

fn cases() -> u32 {
    let cases = std::env::var("PROPTEST_CASES").ok();
    cases.and_then(|cases| cases.parse().ok()).unwrap_or(16)
}

proptest! {
    #![proptest_config(ProptestConfig { failure_persistence: None, ..ProptestConfig::with_cases(cases()) })]

    #[test]
    fn indent_then_outdent_gives_the_text_back(text in list(), at: Index, to: Index, is_caret: bool) {
        let marked = selected(&text, at, if is_caret { at } else { to });
        let Some(nested) = try_run(indent, &marked) else {
            return Ok(());
        };
        prop_assert_eq!(count_items(&plain(&nested)), count_items(&text), "{} to {}", marked, nested);
        if plain(&nested) == text || !is_caret {
            return Ok(());
        }
        let back = try_run(outdent, &nested).expect("the caret is in a list");
        prop_assert_eq!(back, marked, "through {}", nested);
    }

    #[test]
    fn toggling_a_style_twice_gives_the_text_back(
        words in prop::collection::vec(prop::sample::select(vec!["a", "word", "é", "x.y", "(b)"]), 1..6),
        separator in prop::sample::select(vec![" ", "\n", "\n- ", "\n> ", "\n\n", "\r\n"]),
        at: Index,
        to: Index,
        style in prop::sample::select(vec![
            TextStyle::Strong,
            TextStyle::Emphasis,
            TextStyle::Strikethrough,
            TextStyle::Highlight,
            TextStyle::Code,
        ]),
    ) {
        let text = words.join(separator);
        let marked = selected(&text, at, to);
        let toggle = |marked: &str| {
            try_run(|note, selections| toggle_style(note, selections, style), marked)
                .expect("styles always answer")
        };
        let once = toggle(&marked);
        if plain(&once) != text {
            prop_assert_eq!(plain(&toggle(&once)), text, "{} to {}", marked, once);
        }
    }

    #[test]
    fn toggling_a_line_twice_gives_the_text_back(
        words in prop::collection::vec(prop::sample::select(vec!["a", "b *c*", "é"]), 1..5),
        separator in prop::sample::select(vec!["\n", "\n\n", "\r\n"]),
        prefix in prop::sample::select(vec!["", "- ", "> "]),
        at: Index,
        to: Index,
        level in 1u8..=6,
    ) {
        let text = words.iter().map(|word| format!("{prefix}{word}")).collect::<Vec<_>>().join(separator);
        let marked = selected(&text, at, to);
        let heading = |marked: &str| {
            try_run(|note, selections| toggle_heading(note, selections, level), marked)
                .expect("headings always answer")
        };
        let once = heading(&marked);
        prop_assert!(plain(&once) != text);
        prop_assert_eq!(plain(&heading(&once)), &*text, "{} to {}", marked, once);
        if prefix == "- " && separator != "\n\n" {
            let once = try_run(toggle_task, &marked).expect("tasks always answer");
            let twice = try_run(toggle_task, &once).expect("tasks always answer");
            prop_assert_eq!(plain(&twice), &*text, "{} to {}", marked, once);
        }
    }

    /// Nothing panics, and every answer is a change that fits the text.
    #[test]
    fn every_command_answers_on_any_text(
        pieces in prop::collection::vec(prop::sample::select(PIECES), 0..30),
        at: Index,
        to: Index,
    ) {
        let text = pieces.concat();
        let marked = selected(&text, at, to);
        let (text, selections) = unmark(&marked);
        let text = snapshot(&text);
        let note = Note::parse(&text, LineEnding::Lf).expect("the source fits");
        let styles = [TextStyle::Strong, TextStyle::Emphasis, TextStyle::Code];
        let answers = [
            indent(note.clone(), &selections),
            outdent(note.clone(), &selections),
            insert_newline(note.clone(), &selections),
            note_text::commands::insert_line_break(note.clone(), &selections),
            toggle_task(note.clone(), &selections),
            note_text::commands::toggle_task_done(note.clone(), &selections, markdown::Date::new(2026, 10, 11)),
            note_text::commands::toggle_link(note.clone(), &selections),
            note_text::commands::paste_link(note.clone(), &selections, "https://a.b"),
            toggle_heading(note.clone(), &selections, 2),
        ];
        let styled = styles.map(|style| toggle_style(note.clone(), &selections, style));
        for answer in answers.into_iter().chain(styled) {
            let answer = answer.unwrap_or_else(|error| panic!("{error} for {marked:?}"));
            if let Some(edited) = answer {
                let after = text.apply(&edited.changes);
                for selection in edited.selections.iter() {
                    prop_assert!(after.is_char_boundary(selection.head), "{}", marked);
                    prop_assert!(after.is_char_boundary(selection.anchor), "{}", marked);
                }
            }
        }
    }
}

const PIECES: &[&str] = &[
    "\n",
    "\n",
    "\n\n",
    "\r\n",
    " ",
    "  ",
    "\t",
    "a",
    "word",
    "é",
    "- ",
    "* ",
    "1. ",
    "9. ",
    "\n- ",
    "\n  - ",
    "\n\t- ",
    "\n2. ",
    "- [ ] ",
    "- [x] ",
    "> ",
    "\n> ",
    "> [!note] ",
    "# ",
    "\n===\n",
    "\n---\n",
    "```\n",
    "$$\n",
    "%%\n",
    "`",
    "**",
    "*",
    "~~",
    "==",
    "[",
    "](b)",
    "[[a]]",
    "| a |\n| - |\n",
    "[^1]: ",
    "https://a.b",
    "<div>\n",
    "\\",
    "[a]: b\n",
];
