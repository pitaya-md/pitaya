use std::{cell::Cell, rc::Rc};

use gpui::{
    App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable, InteractiveElement,
    IntoElement, Render, SharedString, Styled, TestAppContext, Window, div,
};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};
use workspace::{Command, Commands, Item, ItemEvent, ItemKind, ItemKinds, Location, actions::*};

use crate::support::TestWindow;

const NOTES: &[(&str, &str)] = &[("a.md", "first"), ("b.md", "second")];

/// The view of a plugin, which has one type for all the views that plugins register.
struct PluginView {
    title: SharedString,
    state: Value,
    focus: FocusHandle,
}

impl PluginView {
    fn kind(id: &'static str, title: &'static str) -> ItemKind {
        ItemKind::new(id, title, move |request, _, cx| {
            let state = request.location.state;
            cx.spawn(async move |cx| {
                Ok(cx.new(|cx| Self {
                    title: title.into(),
                    state,
                    focus: cx.focus_handle(),
                }))
            })
        })
    }
}

impl EventEmitter<ItemEvent> for PluginView {}

impl Focusable for PluginView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for PluginView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().track_focus(&self.focus).size_full()
    }
}

impl Item for PluginView {
    fn title(&self, _: &App) -> SharedString {
        self.title.clone()
    }

    fn state(&self, _: &App) -> Value {
        self.state.clone()
    }
}

fn shown_view(window: &TestWindow, cx: &TestAppContext) -> Option<Entity<PluginView>> {
    window.workspace(cx).read_with(cx, |workspace, cx| {
        workspace.pane().read(cx).active_item()?.downcast()
    })
}

fn stored_views(window: &TestWindow) -> Vec<(String, Value, String)> {
    let stored = window.on_disk(".pitaya/workspace.json").unwrap();
    let stored: Value = serde_json::from_str(&stored).unwrap();
    let panes = stored["panes"].as_object().unwrap().values();
    let tabs = panes.flat_map(|pane| pane["tabs"].as_array().unwrap());
    let views = tabs.filter_map(|tab| {
        let kind = tab["viewId"].as_str()?.to_owned();
        let title = tab["title"].as_str()?.to_owned();
        Some((kind, tab["viewState"].clone(), title))
    });
    views.collect()
}

#[gpui::test]
fn views_come_and_go_with_their_plugin_and_keep_their_state(cx: &mut TestAppContext) {
    let mut window = TestWindow::new(NOTES, cx);
    cx.update(|cx| {
        ItemKinds::add(PluginView::kind("dataview-table", "Table"), cx).unwrap();
        ItemKinds::add(PluginView::kind("dataview-list", "List"), cx).unwrap();
        assert!(ItemKinds::add(PluginView::kind("dataview-list", "Other"), cx).is_err());
    });
    window.update(cx, |workspace, window, cx| {
        for (kind, state) in [("dataview-list", json!(1)), ("dataview-table", json!(2))] {
            workspace.open(Location::new(kind, None, state), window, cx);
        }
    });
    assert_eq!(
        shown_view(&window, cx)
            .unwrap()
            .read_with(cx, |view, _| view.title.clone()),
        "Table"
    );
    shown_view(&window, cx)
        .unwrap()
        .update(cx, |view, _| view.state = json!({ "row": 7 }));

    cx.update(|cx| ItemKinds::remove("dataview-table", cx));
    cx.run_until_parked();
    assert!(window.shows("missing-view", cx));
    window.close(cx);
    let table = (
        "dataview-table".to_owned(),
        json!({ "row": 7 }),
        "Table".to_owned(),
    );
    let list = ("dataview-list".to_owned(), json!(1), "List".to_owned());
    assert_eq!(stored_views(&window), [list.clone(), table.clone()]);

    window.reopen(cx);
    assert!(window.shows("missing-view", cx));
    window.act(PreviousTab, cx);
    assert!(!window.shows("missing-view", cx));
    window.act(NextTab, cx);

    cx.update(|cx| ItemKinds::add(PluginView::kind("dataview-table", "Table"), cx).unwrap());
    cx.run_until_parked();
    let state = shown_view(&window, cx).unwrap();
    assert_eq!(
        state.read_with(cx, |view, _| view.state.clone()),
        json!({ "row": 7 })
    );
    window.close(cx);
    assert_eq!(stored_views(&window), [list, table]);
}

#[gpui::test]
fn commands_of_a_plugin_work_until_it_is_turned_off(cx: &mut TestAppContext) {
    let window = TestWindow::new(NOTES, cx);
    window.open_note("a.md", cx);
    let runs = Rc::new(Cell::new(0));
    let command = |id: &'static str, keys: &'static str| {
        let runs = runs.clone();
        Command::in_workspace(id, "Count", move |_, _, _| runs.set(runs.get() + 1)).keys(keys)
    };
    cx.update(|cx| {
        let commands = [
            command("words:one", "secondary-j"),
            command("words:two", "secondary-u"),
        ];
        Commands::register("Words", commands, cx).unwrap();
        assert!(Commands::register("Words", [command("words:one", "secondary-y")], cx).is_err());
    });
    window.keys("secondary-j secondary-u secondary-y", cx);
    assert_eq!(runs.get(), 2);
    cx.update(|cx| Commands::unregister(&["words:one"], cx));
    window.keys("secondary-j secondary-u", cx);
    assert_eq!(runs.get(), 3);
    window.open_note("b.md", cx);
    window.keys("secondary-{", cx);
    assert_eq!(window.tabs(cx), [["a.md*", "b.md"]]);
}
