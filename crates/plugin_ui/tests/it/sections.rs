use gpui::TestAppContext;
use test_window::TestWindow;

use crate::support::{drawn, init, plugin, published, start, wait_until, wait_until_still};

const NOTE: &str = "First\n\n> [!tip] Read *this*\n> It is a [[Other|link]]\n\n\
                    ![[dot.png|300]]\n\n| A | B |\n| - | - |\n| 1 | 2 |\n\n- [ ] Paint\n\nLate\n";
const FILES: &[(&str, &str)] = &[("Note.md", NOTE), ("Other.md", "Other\n"), ("dot.png", "")];

const WATCHES_ALL: &str = "this.registerMarkdownPostProcessor((el, ctx) => {
    class Child extends require('obsidian').MarkdownRenderChild {
        onload() {
            if (el.textContent !== 'Late') return;
            window.setTimeout(() => el.createEl('b', { text: ' but here' }), 50);
        }
    }
    ctx.addChild(new Child(el));
})";

const MARKS_ALL: &str = "this.registerMarkdownPostProcessor((el) => {
    const image = el.querySelector('img');
    if (image) el.createEl('p', { text: [image.getAttribute('src').startsWith('app://'),
        image.getAttribute('width'), image.getAttribute('alt')].join() });
    if (el.querySelector('.callout')) el.createEl('p', { text: 'seen' });
})";

#[gpui::test]
fn only_a_block_that_a_plugin_changes_is_replaced(cx: &mut TestAppContext) {
    let window = TestWindow::new(FILES, init, cx);
    window.open_note("Note.md", cx);
    start(&window, plugin("watcher", WATCHES_ALL), cx);
    wait_until("the late change shows", cx, |cx| {
        drawn(&window, cx) == ["Late\nbut here"]
    });
}

#[gpui::test]
fn a_block_that_a_plugin_changes_keeps_its_picture_and_callout(cx: &mut TestAppContext) {
    let window = TestWindow::new(FILES, init, cx);
    window.open_note("Note.md", cx);
    start(&window, plugin("marker", MARKS_ALL), cx);
    wait_until("both blocks show", cx, |cx| {
        matches!(&*drawn(&window, cx), [callout, picture]
            if callout.contains("Read this") && callout.contains("It is a link")
                && callout.contains("seen") && picture.contains("true,300,dot.png"))
    });
}

#[gpui::test]
#[ignore = "needs the plugins in tools/obsidian-corpus/cache"]
fn tasks_leaves_a_note_without_queries_as_it_is(cx: &mut TestAppContext) {
    let window = TestWindow::new(FILES, init, cx);
    window.open_note("Note.md", cx);
    start(&window, published("obsidian-tasks-plugin"), cx);
    wait_until_still(&window, cx);
    let blocks = drawn(&window, cx);
    assert!(
        blocks.iter().all(|block| block.contains("Paint")),
        "{blocks:?}"
    );
}
