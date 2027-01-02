#![allow(
    clippy::unwrap_used,
    reason = "helpers outside #[test] functions unwrap too"
)]

use canvas_ui::CanvasTab;
use gpui::{Entity, TestAppContext};
use test_window::TestWindow;

const PLAN: &str = r##"{"nodes":[
{"id":"text","type":"text","text":"Hello [[Trip]]","x":0,"y":0,"width":250,"height":120},
{"id":"note","type":"file","file":"Trip.md","subpath":"#Day 1","x":300,"y":0,"width":250,"height":120},
{"id":"gone","type":"file","file":"Salaries.md","x":0,"y":200,"width":250,"height":120}
],"edges":[{"id":"e","fromNode":"text","toNode":"note"}]}"##;

fn open(plan: &str, cx: &mut TestAppContext) -> (TestWindow, Entity<CanvasTab>) {
    let trip = "# Trip\n\n## Day 1\n\nBeach\n\n## Day 2\n\nHome\n";
    let files = [("Plan.canvas", plan), ("Trip.md", trip)];
    let init = |cx: &mut gpui::App| canvas_ui::init(cx).unwrap();
    let window = TestWindow::new(&files, init, cx);
    window.open_note("Plan.canvas", cx);
    let tab = window.workspace(cx).read_with(cx, |workspace, cx| {
        let item = workspace.pane().read(cx).active_item().unwrap();
        item.downcast::<CanvasTab>().unwrap()
    });
    cx.run_until_parked();
    (window, tab)
}

fn text(tab: &Entity<CanvasTab>, id: &str, cx: &TestAppContext) -> Option<String> {
    tab.read_with(cx, |tab, _| tab.card_text(id).map(str::to_owned))
}

#[gpui::test]
fn a_canvas_shows_its_cards_and_follows_the_files(cx: &mut TestAppContext) {
    let (window, tab) = open(PLAN, cx);
    assert!(window.shows("canvas-page", cx));
    assert_eq!(text(&tab, "text", cx).unwrap(), "Hello [[Trip]]");
    assert_eq!(text(&tab, "note", cx).unwrap(), "## Day 1\n\nBeach");
    assert_eq!(text(&tab, "gone", cx), None);

    window.write_outside("Trip.md", "## Day 1\n\nMountains and a lake\n", cx);
    assert_eq!(
        text(&tab, "note", cx).unwrap(),
        "## Day 1\n\nMountains and a lake"
    );
    // Like in the vault of a team where this person only reads.
    window.vault(cx).update(cx, |open, cx| {
        open.vault().set_permission(Some(|_: &_| false));
        open.follow_permission(cx);
    });
    window.write_outside("Plan.canvas", &PLAN.replace("Hello", "Bye"), cx);
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    cx.run_until_parked();
    assert_eq!(text(&tab, "text", cx).unwrap(), "Bye [[Trip]]");
}

#[gpui::test]
fn a_link_in_a_canvas_leads_to_its_card(cx: &mut TestAppContext) {
    let (window, tab) = open(PLAN, cx);
    let place = PLAN.find("Salaries").unwrap();
    window.update(cx, |workspace, window, cx| {
        workspace.open_path(
            test_window::vault_path("Plan.canvas"),
            Some(place..place),
            window,
            cx,
        );
    });
    cx.run_until_parked();
    tab.read_with(cx, |tab, _| assert_eq!(tab.active_card(), Some("gone")));
}

#[gpui::test]
fn a_file_that_is_no_canvas_stays_as_it_is(cx: &mut TestAppContext) {
    let broken = "{\"nodes\": [oh no";
    let (window, tab) = open(broken, cx);
    assert!(tab.read_with(cx, |tab, _| tab.problem().is_some()));
    window.save(cx);
    assert_eq!(window.on_disk("Plan.canvas").unwrap(), broken);
}
