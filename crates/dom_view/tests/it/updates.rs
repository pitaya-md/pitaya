use gpui::TestAppContext;
use pretty_assertions::assert_eq;

use crate::support::TestView;

#[gpui::test]
fn changes_move_what_comes_after_them(cx: &mut TestAppContext) {
    let css = ".open { height: 50px } .closed { display: none } #list:empty { height: 3px }";
    let body = r#"<div id="list"><p id="a" style="margin:0">a</p></div><div id="after">end</div>"#;
    let mut view = TestView::new(css, body, cx);
    assert_eq!(view.place("after", cx)[1], 20.0);

    view.insert(r#"<div id="b" class="open">b</div>"#, "list", Some("a"), cx);
    assert_eq!(view.place("a", cx)[1], 50.0);
    assert_eq!(view.place("after", cx)[1], 70.0);
    view.set("b", "class", "closed", cx);
    assert!(!view.is_drawn("b", cx));
    assert_eq!(view.place("after", cx)[1], 20.0);
    view.set("b", "class", "", cx);
    assert_eq!(view.place("after", cx)[1], 40.0);
    view.set_text(
        "b",
        "one two three four five six seven eight nine ten eleven twelve",
        cx,
    );
    assert_eq!(view.place("after", cx)[1], 60.0);

    view.remove("b", cx);
    view.remove("a", cx);
    assert_eq!(view.place("after", cx)[1], 3.0);
}
