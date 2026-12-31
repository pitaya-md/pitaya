use gpui::TestAppContext;
use plugin_host::dom::{FieldSelection, Mutation};
use pretty_assertions::assert_eq;

use crate::support::TestView;

#[gpui::test]
fn a_click_reaches_what_listens_to_it(cx: &mut TestAppContext) {
    let css = "#a, #b { height: 40px } #c { display: block; height: 40px }";
    let body =
        r##"<div id="a"><b id="inner">text</b></div><div id="b">b</div><a id="c" href="#">c</a>"##;
    let view = TestView::new(css, body, cx);
    view.listen("a", &["click", "mousedown"], cx);
    view.click("inner", cx);
    assert_eq!(view.told(cx), ["mousedown inner", "click inner"]);
    view.click("b", cx);
    assert!(view.told(cx).is_empty());
    view.click("c", cx);
    assert_eq!(view.told(cx), ["focus c", "click c"]);
}

#[gpui::test]
fn typing_into_a_field_tells_each_change_and_keeps_the_text(cx: &mut TestAppContext) {
    let css = "input { width: 200px; height: 30px }";
    let view = TestView::new(css, r#"<input id="field" value="a"/>"#, cx);
    view.listen("field", &["keydown"], cx);
    view.click("field", cx);
    assert_eq!(view.told(cx), ["focus field", "click field"]);
    view.keys("cmd-a", cx);
    view.told(cx);
    view.typed("xy", cx);
    let told = view.told(cx);
    let inputs = told.iter().filter(|event| event.starts_with("input"));
    assert_eq!(
        inputs.collect::<Vec<_>>(),
        ["input field x", "input field xy"]
    );

    // The plugin answers to the first letter when the second one is there already.
    let set = |value: &str, revision, cx: &mut TestAppContext| {
        let id = view.find("field", cx);
        let value = value.into();
        let mutation = Mutation::SetValue {
            id,
            value,
            revision,
        };
        view.apply(&[mutation], cx);
    };
    set("X", 1, cx);
    view.typed("z", cx);
    let told = view.told(cx);
    assert_eq!(told.last().unwrap(), "input field xyz");
    // It may set a value that the field had before.
    set("x", 3, cx);
    view.typed("!", cx);
    assert_eq!(view.told(cx).last().unwrap(), "input field x!");
    set("other", 4, cx);
    view.keys("enter", cx);
    view.typed("!", cx);
    assert_eq!(view.told(cx).last().unwrap(), "input field other!");

    let caret = Mutation::SetSelection {
        id: view.find("field", cx),
        selection: FieldSelection(5, 5),
        revision: 5,
    };
    view.apply(&[caret], cx);
    view.typed("s", cx);
    assert_eq!(view.told(cx).last().unwrap(), "input field others!");
}
