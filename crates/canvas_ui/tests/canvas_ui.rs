#![allow(
    clippy::unwrap_used,
    reason = "helpers outside #[test] functions unwrap too"
)]

use canvas_ui::CanvasTab;
use gpui::{
    Entity, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, Pixels, Point, TestAppContext,
    VisualTestContext, point, px,
};
use json_canvas::Content;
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

fn middle(card: &'static str, cx: &mut TestAppContext) -> Point<Pixels> {
    let mut visual = VisualTestContext::from_window(cx.windows()[0], cx);
    visual.update(|window, _| window.refresh());
    visual.debug_bounds(card).unwrap().center()
}

fn drag(from: Point<Pixels>, by: (f32, f32), cx: &mut TestAppContext) {
    let mut visual = VisualTestContext::from_window(cx.windows()[0], cx);
    let to = from + point(px(by.0), px(by.1));
    visual.simulate_mouse_move(from, None, Modifiers::none());
    visual.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    visual.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
    visual.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
}

fn double_click(position: Point<Pixels>, cx: &mut TestAppContext) {
    let mut visual = VisualTestContext::from_window(cx.windows()[0], cx);
    for click_count in [1, 2] {
        visual.simulate_event(MouseDownEvent {
            position,
            click_count,
            button: MouseButton::Left,
            ..MouseDownEvent::default()
        });
        visual.simulate_event(MouseUpEvent {
            position,
            click_count,
            button: MouseButton::Left,
            ..MouseUpEvent::default()
        });
    }
    cx.run_until_parked();
}

#[gpui::test]
fn an_edit_writes_only_what_changes_and_undo_takes_it_back(cx: &mut TestAppContext) {
    let plan = PLAN.replace(
        "\"type\":\"text\",",
        "\"type\":\"text\",\"mine\":[1, 2.50],",
    );
    let (window, tab) = open(&plan, cx);
    let file = |cx: &mut TestAppContext| {
        window.save(cx);
        window.on_disk("Plan.canvas").unwrap()
    };
    let card = middle("canvas-card-text", cx);
    drag(card, (30., 40.), cx);
    let moved = plan.replacen("\"x\":0,\"y\":0", "\"x\":30,\"y\":40", 1);
    assert_eq!(file(cx), moved);
    window.keys("ctrl-z", cx);
    assert_eq!(file(cx), plan);

    double_click(middle("canvas-card-text", cx), cx);
    assert!(window.shows("canvas-writing", cx));
    window.typed("!", cx);
    window.typed(" \"Yes\"", cx);
    let written = plan.replace("[[Trip]]", "[[Trip]]! \\\"Yes\\\"");
    assert_eq!(file(cx), written);
    window.keys("escape", cx);
    assert!(!window.shows("canvas-writing", cx));
    assert_eq!(text(&tab, "text", cx).unwrap(), "Hello [[Trip]]! \"Yes\"");
    window.keys("ctrl-z", cx);
    assert_eq!(file(cx), plan);
    window.keys("ctrl-shift-z", cx);
    assert_eq!(file(cx), written);

    window.keys("delete", cx);
    let canvas = tab.read_with(cx, |tab, _| tab.canvas().clone());
    assert_eq!((canvas.nodes.len(), canvas.edges.len()), (2, 0));
    window.keys("ctrl-z ctrl-z", cx);
    assert_eq!(file(cx), plan);

    // A card without text was never there.
    let empty = middle("canvas-card-gone", cx) + point(px(300.), px(0.));
    double_click(empty, cx);
    window.keys("escape", cx);
    assert_eq!(file(cx), plan);
    double_click(empty, cx);
    window.typed("New", cx);
    window.keys("escape", cx);
    assert!(file(cx).contains("},\n{\"id\":"));
    assert_eq!(tab.read_with(cx, |tab, _| tab.canvas().nodes.len()), 4);
}

#[gpui::test]
fn colors_groups_and_labels_are_written_as_single_fields(cx: &mut TestAppContext) {
    let (window, tab) = open(PLAN, cx);
    let file = |cx: &mut TestAppContext| {
        window.save(cx);
        window.on_disk("Plan.canvas").unwrap()
    };
    let click = |position: Point<Pixels>, cx: &mut TestAppContext| {
        let mut visual = VisualTestContext::from_window(cx.windows()[0], cx);
        visual.simulate_click(position, Modifiers::none());
        cx.run_until_parked();
    };
    click(middle("canvas-card-text", cx), cx);
    window.click("canvas-color", cx);
    window.click("canvas-color-Green", cx);
    let green = "\"width\":250,\"height\":120,\"color\":\"4\"},\n{\"id\":\"note\"";
    let colored = PLAN.replace("\"width\":250,\"height\":120},\n{\"id\":\"note\"", green);
    assert_eq!(file(cx), colored);
    window.click("canvas-color", cx);
    window.click("canvas-color-No Color", cx);
    assert_eq!(file(cx), PLAN);

    window.keys("ctrl-a", cx);
    window.click("canvas-group", cx);
    window.typed("All", cx);
    window.keys("enter", cx);
    assert!(!window.shows("canvas-naming", cx));
    let canvas = tab.read_with(cx, |tab, _| tab.canvas().clone());
    let group = Content::Group {
        label: Some("All".into()),
        background: None,
    };
    assert_eq!(canvas.nodes[0].content, group);
    assert_eq!(canvas.nodes[0].area.sides(), [-20., -20., 570., 340.]);
    window.keys("enter", cx);
    window.typed("Other", cx);
    window.keys("escape", cx);
    window.keys("ctrl-z ctrl-z", cx);
    assert_eq!(file(cx), PLAN);

    let between = |cx: &mut TestAppContext| {
        let (from, to) = (
            middle("canvas-card-text", cx),
            middle("canvas-card-note", cx),
        );
        point((from.x + to.x) / 2., from.y)
    };
    double_click(between(cx), cx);
    window.typed("then", cx);
    window.keys("enter", cx);
    let labeled = PLAN.replace("\"note\"}]", "\"note\",\"label\":\"then\"}]");
    assert_eq!(file(cx), labeled);
}

#[gpui::test]
fn a_canvas_that_the_person_may_only_read_stays_as_it_is(cx: &mut TestAppContext) {
    let (window, _) = open(PLAN, cx);
    window.vault(cx).update(cx, |open, cx| {
        open.vault().set_permission(Some(|_: &_| false));
        open.follow_permission(cx);
    });
    cx.run_until_parked();
    drag(middle("canvas-card-text", cx), (30., 40.), cx);
    double_click(middle("canvas-card-text", cx), cx);
    window.keys("delete", cx);
    window.save(cx);
    assert!(!window.shows("canvas-writing", cx));
    assert_eq!(window.on_disk("Plan.canvas").unwrap(), PLAN);
}

#[gpui::test]
fn a_file_that_changes_during_a_drag_ends_it(cx: &mut TestAppContext) {
    let (window, tab) = open(PLAN, cx);
    let gone = middle("canvas-card-gone", cx);
    let mut visual = VisualTestContext::from_window(cx.windows()[0], cx);
    let to = gone + point(px(50.), px(50.));
    visual.simulate_mouse_move(gone, None, Modifiers::none());
    visual.simulate_mouse_down(gone, MouseButton::Left, Modifiers::none());
    visual.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());

    let other = r#"{"nodes":[{"id":"text","type":"text","text":"Only","x":0,"y":0,"width":250,"height":120}]}"#;
    window.write_outside("Plan.canvas", other, cx);
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    cx.run_until_parked();
    assert_eq!(tab.read_with(cx, |tab, _| tab.canvas().nodes.len()), 1);

    let mut visual = VisualTestContext::from_window(cx.windows()[0], cx);
    visual.simulate_mouse_move(gone, MouseButton::Left, Modifiers::none());
    visual.simulate_mouse_up(gone, MouseButton::Left, Modifiers::none());
    window.save(cx);
    assert_eq!(window.on_disk("Plan.canvas").unwrap(), other);
}
