use crate::support::EditorTest;
use editor::{Decoration, DecorationSet};
use gpui::TestAppContext;
use pretty_assertions::assert_eq;
use serde_json::Value;

impl EditorTest<'_> {
    fn connect_reader(&mut self) {
        self.cx.simulate_accessibility_activation();
        self.run_until_parked();
    }

    /// The role of the text, and the rows that a screen reader gets.
    fn read_aloud(&mut self) -> (String, Vec<String>) {
        self.edit(|_, _, cx| cx.notify());
        let tree = self.update(|window, _| window.debug_a11y_tree_json().unwrap());
        let tree: Value = serde_json::from_str(&tree).unwrap();
        let text = |value: &Value| value.as_str().unwrap().to_owned();
        let nodes = &tree["nodes"];
        let editor = &nodes[text(&tree["gpui_focus"])];
        let mut runs = Vec::new();
        let mut rest = vec![editor];
        while let Some(node) = rest.pop() {
            if node["aria"]["role"] == "TextRun" {
                runs.push(text(&node["aria"]["value"]));
            }
            let children = node["children"].as_array().into_iter().flatten().rev();
            rest.extend(children.map(|id| &nodes[text(id)]));
        }
        (text(&editor["aria"]["role"]), runs)
    }
}

#[gpui::test]
fn a_screen_reader_gets_the_text_that_shows(cx: &mut TestAppContext) {
    let mut test = EditorTest::wrapped("one **two** three\nlink [[a]] end\n|", 12, cx);
    test.connect_reader();
    let hidden = [4..6, 9..11, 23..25, 26..28];
    test.edit(|editor, _, cx| {
        let layer = editor.add_decoration_layer(0);
        let hidden = hidden.map(|range| Decoration::hide(range.clone()).revealed_by(range));
        let set = DecorationSet::new(editor.snapshot(), hidden).unwrap();
        editor.set_decorations(layer, set, cx);
    });
    let rows = ["one two ", "three\n", "link a end\n", ""];
    let rows = rows.map(str::to_owned).to_vec();
    assert_eq!(
        test.read_aloud(),
        ("MultilineTextInput".to_owned(), rows.clone())
    );

    test.edit(|editor, _, cx| editor.set_reading(true, cx));
    assert_eq!(test.read_aloud(), ("Document".to_owned(), rows));
}
