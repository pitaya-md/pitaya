use std::{path::Path, sync::Arc};

use gpui::{Resource, TestAppContext};
use markdown_ui::ReadingText;

const HUGE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../picture_limits/src/huge.png"
);

#[gpui::test]
fn a_huge_picture_gives_way_to_a_way_out_of_the_app(cx: &mut TestAppContext) {
    cx.update(ui::init);
    let find = |_: &str| Some(Resource::Path(Arc::from(Path::new(HUGE))));
    let (_, cx) = cx.add_window_view(|window, cx| {
        ReadingText::with_pictures("![sun](huge.png)".into(), find, window, cx)
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("open-picture").is_some());
}
