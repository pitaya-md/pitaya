#![allow(
    clippy::unwrap_used,
    reason = "helpers outside #[test] functions unwrap too"
)]

use gpui::{App, Entity, TestAppContext};
use pretty_assertions::assert_eq;
use tags_ui::{RenameTagDialog, TagPage, TagsPanel, VaultTags};
use test_window::TestWindow;
use workspace::{
    Item,
    actions::{PreviousTab, ShowPanel},
};

const NOTES: &[(&str, &str)] = &[
    ("Plan.md", "#work/project #idea"),
    ("Log.md", "#Work"),
    ("deep/Call.md", "#work/people #work"),
    ("None.md", "no tag"),
];

fn init(cx: &mut App) {
    live_index::init(cx);
    tags_ui::init(cx).unwrap();
}

fn open_tags(cx: &mut TestAppContext) -> TestWindow {
    let window = TestWindow::new(NOTES, init, cx);
    window.act(ShowPanel(TagsPanel::ID.into()), cx);
    window
}

/// Each tag in a line, with `+` when others are below it and `-` when they show.
fn tags(window: &TestWindow, cx: &TestAppContext) -> Vec<String> {
    window.workspace(cx).read_with(cx, |workspace, cx| {
        let panel = workspace.panel::<TagsPanel>().unwrap().read(cx);
        let rows = panel.rows(cx).into_iter().map(|row| {
            let mark = match row.is_expanded {
                Some(true) => "-",
                Some(false) => "+",
                None => "",
            };
            let star = if row.is_active { "*" } else { "" };
            let indent = "  ".repeat(row.depth.into());
            format!("{indent}{mark}{} {}{star}", row.name, row.count)
        });
        rows.collect()
    })
}

fn page(window: &TestWindow, cx: &TestAppContext) -> Entity<TagPage> {
    window.workspace(cx).read_with(cx, |workspace, cx| {
        let item = workspace.pane().read(cx).active_item().unwrap();
        item.downcast::<TagPage>().unwrap()
    })
}

#[gpui::test]
fn the_picker_adds_a_tag_and_takes_it_away(cx: &mut TestAppContext) {
    let window = TestWindow::new(NOTES, init, cx);
    window.open_note("None.md", cx);

    window.keys("secondary-t", cx);
    window.typed("proj", cx);
    window.keys("enter", cx);
    let tagged = "---\ntags:\n  - work/project\n---\nno tag";
    assert_eq!(window.on_disk("None.md").unwrap(), tagged);
    window.keys("enter", cx);
    assert_eq!(window.on_disk("None.md").unwrap(), "no tag");

    window.keys("secondary-a", cx);
    window.typed("Brand-New", cx);
    window.keys("enter escape", cx);
    assert!(window.text(cx).contains("  - Brand-New\n"));
    window.typed("Typed ", cx);
    assert!(window.text(cx).contains("Typed "));
}

#[gpui::test]
fn a_tag_gets_another_name_in_every_note(cx: &mut TestAppContext) {
    let window = open_tags(cx);
    set_color("work", Some("#ef4444"), &window, cx);
    window.keys("down right enter", cx);
    window.open_note("Log.md", cx);
    window.typed("Unsaved ", cx);

    window.update(cx, |workspace, window, cx| {
        RenameTagDialog::open("work".into(), workspace, window, cx);
    });
    window.typed("two words", cx);
    window.keys("enter", cx);
    assert_eq!(window.on_disk("Plan.md").unwrap(), "#work/project #idea");
    window.keys("secondary-a", cx);
    window.typed("Job", cx);
    window.keys("enter", cx);

    assert_eq!(window.text(cx), "Unsaved #Job");
    assert_eq!(window.on_disk("Plan.md").unwrap(), "#Job/project #idea");
    assert_eq!(window.on_disk("deep/Call.md").unwrap(), "#Job/people #Job");
    let open = ["-job 3", "  people 1", "  project 1", "idea 1"];
    assert_eq!(tags(&window, cx), open);
    assert_eq!(color("job", &window, cx).unwrap(), "#ef4444");
    assert_eq!(color("work", &window, cx), None);

    window.act(PreviousTab, cx);
    page(&window, cx).read_with(cx, |page, cx| assert_eq!(page.title(cx), "#job"));
}

fn set_color(tag: &str, color: Option<&str>, window: &TestWindow, cx: &mut TestAppContext) {
    let vault = window.vault(cx);
    let set = cx.update(|cx| {
        VaultTags::of(&vault, cx).update(cx, |tags, cx| tags.set_color(tag, color, cx))
    });
    cx.run_until_parked();
    cx.foreground_executor().block_on(set).unwrap();
}

fn color(tag: &str, window: &TestWindow, cx: &mut TestAppContext) -> Option<String> {
    let vault = window.vault(cx);
    let tags = cx.update(|cx| VaultTags::of(&vault, cx));
    cx.run_until_parked();
    tags.read_with(cx, |tags, _| tags.color_code(tag).map(str::to_owned))
}
