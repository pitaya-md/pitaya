use crate::window::PreviewTest;
use editor::{Selection, Selections};
use gpui::{Modifiers, MouseButton, Pixels, Point, TestAppContext, point, px};
use markdown_ui::{LinkTarget, OpenLink, Subpath};
use pretty_assertions::assert_eq;
use std::{cell::RefCell, rc::Rc};

const NOTE: &str = "\
[a](one%20b.md) [b][ref] <https://c.d> www.e.f g@h.i
[[Note]] [[Note#Part|alias]] [[#^id]] @[[Ana]] #tag/sub x[^1] plain

[ref]: </r e> \"title\"

[^1]: text

end‸";

struct Links<'a> {
    test: PreviewTest<'a>,
    opened: Rc<RefCell<Vec<OpenLink>>>,
}

impl<'a> Links<'a> {
    fn new(note: &str, cx: &'a mut TestAppContext) -> Self {
        let test = PreviewTest::new(note, cx);
        let opened = Rc::new(RefCell::new(Vec::new()));
        let log = opened.clone();
        test.cx.update(|_, cx| {
            let subscription = cx.subscribe(&test.preview, move |_, event: &OpenLink, _| {
                log.borrow_mut().push(event.clone());
            });
            subscription.detach();
        });
        Self { test, opened }
    }

    /// Just inside the character at the first `text`.
    fn position(&self, text: &str) -> Point<Pixels> {
        let offset = self
            .test
            .text()
            .find(text)
            .expect("the text is in the note");
        self.test.position(offset) + point(px(2.), px(0.))
    }

    fn click(&mut self, at: Point<Pixels>, modifiers: Modifiers) -> Vec<OpenLink> {
        self.test.cx.simulate_mouse_move(at, None, modifiers);
        self.test.cx.simulate_click(at, modifiers);
        self.test.cx.run_until_parked();
        self.opened.take()
    }
}

fn open(target: LinkTarget, in_new_tab: bool) -> Vec<OpenLink> {
    vec![OpenLink { target, in_new_tab }]
}

fn note(name: &str, subpath: Option<Subpath>) -> LinkTarget {
    LinkTarget::Note {
        name: name.to_owned(),
        subpath,
    }
}

fn address(destination: &str) -> LinkTarget {
    LinkTarget::Destination(destination.to_owned())
}

#[gpui::test]
fn a_command_click_opens_what_a_link_leads_to(cx: &mut TestAppContext) {
    let mut links = Links::new(NOTE, cx);
    let caret = links.test.read(|editor| editor.selections().clone());
    for (text, target) in [
        ("a](", address("one%20b.md")),
        ("b][", address("/r e")),
        ("https", address("https://c.d")),
        ("www", address("https://www.e.f")),
        ("g@h", address("mailto:g@h.i")),
        ("Note]]", note("Note", None)),
        (
            "alias",
            note("Note", Some(Subpath::Heading("Part".to_owned()))),
        ),
        ("^id", note("", Some(Subpath::Block("id".to_owned())))),
        ("Ana", note("Ana", None)),
        ("tag/sub", LinkTarget::Tag("tag/sub".to_owned())),
        (
            "1] plain",
            LinkTarget::Footnote {
                label: "1".to_owned(),
                definition: NOTE.find("[^1]:"),
            },
        ),
    ] {
        let at = links.position(text);
        assert_eq!(
            links.click(at, Modifiers::command()),
            open(target, true),
            "{text:?}"
        );
    }
    assert_eq!(links.test.read(|editor| editor.selections().clone()), caret);
    let plain = links.position("plain");
    assert_eq!(links.click(plain, Modifiers::command()), []);
}

#[gpui::test]
fn a_plain_click_opens_only_links_into_the_vault(cx: &mut TestAppContext) {
    let mut links = Links::new(NOTE, cx);
    let caret = links.test.read(|editor| editor.selections().clone());
    for (text, target) in [
        ("a](", LinkTarget::Destination("one%20b.md".to_owned())),
        ("Note]]", note("Note", None)),
    ] {
        let at = links.position(text);
        assert_eq!(
            links.click(at, Modifiers::none()),
            open(target, false),
            "{text:?}"
        );
        assert_eq!(links.test.read(|editor| editor.selections().clone()), caret);
    }
    for text in ["https", "tag/sub", "plain"] {
        let at = links.position(text);
        assert_eq!(links.click(at, Modifiers::none()), [], "{text:?}");
    }
}

#[gpui::test]
fn a_link_that_shows_its_syntax_can_be_edited_and_any_can_be_selected(cx: &mut TestAppContext) {
    let mut links = Links::new("[[Note]] and [[Other]] text\n\nend‸", cx);
    let selected = |links: &Links| {
        links
            .test
            .read(|editor| editor.selections().primary().range())
    };

    let (from, to) = (links.position("ther"), links.position("text"));
    let cx = &mut links.test.cx;
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    assert_eq!(links.opened.take(), []);
    assert_eq!(selected(&links), 16..23);

    links
        .test
        .edit(|editor, cx| editor.set_selections(Selections::single(Selection::caret(8)), cx));
    let at = links.position("ote");
    assert_eq!(links.click(at, Modifiers::none()), []);
    assert_eq!(selected(&links), 3..3);

    links.test.edit(|editor, cx| editor.set_source(true, cx));
    let at = links.position("ther");
    assert_eq!(links.click(at, Modifiers::none()), []);
    assert_eq!(selected(&links), 16..16);
}
