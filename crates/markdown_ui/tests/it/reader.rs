use crate::window::PreviewTest;
use editor::Selection;
use gpui::TestAppContext;
use pretty_assertions::assert_eq;
use serde_json::Value;

/// What a screen reader gets of the note, a line for each part, with its name and its state.
fn outline(test: &mut PreviewTest) -> String {
    test.edit(|_, cx| cx.notify());
    let tree = test
        .cx
        .update(|window, _| window.debug_a11y_tree_json().unwrap());
    let tree: Value = serde_json::from_str(&tree).unwrap();
    let nodes = &tree["nodes"];
    let mut outline = String::new();
    let mut rest = vec![(tree["gpui_focus"].as_str().unwrap(), 0)];
    while let Some((id, depth)) = rest.pop() {
        let node = &nodes[id];
        let aria = &node["aria"];
        let role = aria["role"].as_str().unwrap();
        let is_shown = !matches!(role, "TextRun" | "GenericContainer") && depth > 0;
        if is_shown {
            outline.push_str(&"  ".repeat(depth - 1));
            outline.push_str(role);
            for key in ["level", "toggled", "label"] {
                match &aria[key] {
                    Value::Null => {}
                    Value::String(value) => outline.push_str(&format!(" {value}")),
                    value => outline.push_str(&format!(" {value}")),
                }
            }
            outline.push('\n');
        }
        let depth = depth + usize::from(is_shown || depth == 0);
        let children = node["children"].as_array().into_iter().flatten().rev();
        rest.extend(children.map(|child| (child.as_str().unwrap(), depth)));
    }
    outline
}

const NOTE: &str = "\
## Plan for [[Ana]]

- [x] pay **now**
- [ ] call

See [the site](https://example.com).

| Day | Where |
| --- | --- |
| Monday | [[Office]] |

‸end
";

#[gpui::test]
fn a_screen_reader_gets_headings_links_tasks_and_tables(cx: &mut TestAppContext) {
    let mut test = PreviewTest::new(NOTE, cx);
    test.cx.simulate_accessibility_activation();
    let table = "\
Table
  Row
    ColumnHeader Day
    ColumnHeader Where
  Row
    Cell Monday
    Cell Office
      Link Office
";
    let rest = "\
CheckBox True pay now
CheckBox False call
Link the site
";
    let heading = "\
Heading 2 Plan for Ana
  Link Ana
";
    assert_eq!(outline(&mut test), format!("{heading}{rest}{table}"));

    test.edit(|editor, cx| editor.set_selections(Selection::caret(4), cx));
    assert_eq!(outline(&mut test), format!("{rest}{table}"));
    let in_table = NOTE.find("Monday").unwrap();
    test.edit(|editor, cx| editor.set_selections(Selection::caret(in_table), cx));
    assert_eq!(outline(&mut test), format!("{heading}{rest}"));
}
