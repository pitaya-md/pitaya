use gpui::TestAppContext;

use crate::support::TestView;

#[gpui::test]
fn a_very_deep_document_is_cut_and_named(cx: &mut TestAppContext) {
    let depth = 700;
    let body = format!("{}deep{}", "<div>".repeat(depth), "</div>".repeat(depth));
    let view = TestView::new("", &body, cx);
    let unsupported = view.unsupported(cx);
    assert!(unsupported.iter().any(|name| name.contains("too many")));
}
