#![allow(
    clippy::unwrap_used,
    reason = "helpers outside #[test] functions unwrap too"
)]

use std::{
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use gpui::{Entity, TestAppContext};
use graph::NodeKind;
use graph_ui::{GraphTab, Options};
use pretty_assertions::assert_eq;
use secrets::{MemorySecrets, Password};
use sync::{Access, AccessLevel, AccessRule, wire::EncryptionMode};
use sync_client::{Client, ClientOptions, DeviceInfo, SystemClock};
use sync_test_server::TestServer;
use sync_ui::{RemoteChoice, SyncServices, VaultSync};
use test_window::TestWindow;
use workspace::Commands;

const FILES: [(&str, &str); 4] = [
    ("Plan.md", "[[Ideas]] and [[Salaries]]\n"),
    ("Ideas.md", "#work\n"),
    ("Alone.md", "milk\n"),
    (
        ".pitaya/app.json",
        r#"{"tasks":{"quietHoursEnabled":false}}"#,
    ),
];

fn open(services: Option<SyncServices>, cx: &mut TestAppContext) -> TestWindow {
    let init = |cx: &mut gpui::App| {
        cx.set_app_identity("test", "Test");
        if let Some(services) = services {
            cx.set_global(services);
        }
        live_index::init(cx);
        history_ui::init(cx).unwrap();
        sync_ui::init(cx).unwrap();
        graph_ui::init(cx).unwrap();
    };
    TestWindow::new(&FILES, init, cx)
}

fn show(window: &TestWindow, cx: &mut TestAppContext) -> Entity<GraphTab> {
    window.update(cx, |_, window, cx| {
        let show = Commands::get("view.graph", cx).unwrap();
        window.dispatch_action(show.action().boxed_clone(), cx);
    });
    let graph = window.workspace(cx).read_with(cx, |workspace, cx| {
        let item = workspace.pane().read(cx).active_item().unwrap();
        item.downcast::<GraphTab>().unwrap()
    });
    until("a graph that is still", cx, |cx| {
        graph.read_with(cx, |graph, _| graph.is_still() && graph.graph().is_some())
    });
    graph
}

fn until(what: &str, cx: &mut TestAppContext, is_done: impl Fn(&mut TestAppContext) -> bool) {
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
        if is_done(cx) {
            return;
        }
        assert!(Instant::now() < end, "waited too long for {what}");
        thread::sleep(Duration::from_millis(10));
    }
}

fn names(graph: &Entity<GraphTab>, cx: &TestAppContext) -> String {
    let mut names: Vec<_> = graph.read_with(cx, |graph, _| {
        let nodes = graph.graph().unwrap().nodes().iter();
        nodes.map(|node| node.name.to_string()).collect()
    });
    names.sort_unstable();
    names.join(" ")
}

#[gpui::test]
fn filters_change_what_shows_and_a_hidden_graph_waits(cx: &mut TestAppContext) {
    let window = open(None, cx);
    let graph = show(&window, cx);
    assert_eq!(names(&graph, cx), "Alone.md Ideas.md Plan.md Salaries");

    let set = |options: Options, cx: &mut TestAppContext| {
        graph.update(cx, |graph, cx| graph.set_options(options, cx));
        cx.run_until_parked();
        names(&graph, cx)
    };
    let options = Options {
        tags: true,
        orphans: false,
        ..Options::default()
    };
    assert_eq!(set(options, cx), "Ideas.md Plan.md Salaries work");
    assert_eq!(
        set(Options::default(), cx),
        "Alone.md Ideas.md Plan.md Salaries"
    );

    let search = |text: &str, cx: &mut TestAppContext| {
        graph.update(cx, |graph, cx| graph.search_for(text, cx));
        cx.run_until_parked();
        names(&graph, cx)
    };
    assert_eq!(search("milk", cx), "Alone.md");
    assert_eq!(search("/mi.k/", cx), "Alone.md");
    assert_eq!(search("-milk", cx), "Ideas.md Plan.md Salaries");

    window.open_note("Alone.md", cx);
    assert_eq!(search("", cx), "Ideas.md Plan.md Salaries");
    show(&window, cx);
    assert_eq!(names(&graph, cx), "Alone.md Ideas.md Plan.md Salaries");
}

#[gpui::test]
fn an_edit_adds_a_link_and_leaves_the_notes_near_their_places(cx: &mut TestAppContext) {
    let window = open(None, cx);
    let graph = show(&window, cx);
    let places = |cx: &TestAppContext| {
        graph.read_with(cx, |graph, _| {
            let nodes = graph.graph().unwrap().nodes().iter().zip(graph.places());
            let notes = nodes.filter(|(node, _)| node.kind == NodeKind::Note);
            notes.map(|(_, place)| *place).collect::<Vec<_>>()
        })
    };
    let before = places(cx);
    window.write_outside("Ideas.md", "#work [[Plan]] [[New]]\n", cx);
    window.rescan(cx);
    until("the new link", cx, |cx| {
        names(&graph, cx).contains("New") && graph.read_with(cx, |graph, _| graph.is_still())
    });
    for (old, new) in before.iter().zip(places(cx)) {
        let moved = (old.x - new.x).hypot(old.y - new.y);
        assert!(moved < 150., "{moved}");
    }
}

const OWN: &str = "ada@example.org";

fn computer() -> DeviceInfo {
    DeviceInfo {
        name: "Computer".to_owned(),
        kind: "macos".to_owned(),
    }
}

#[gpui::test]
fn a_closed_folder_takes_the_names_of_missing_notes_away(cx: &mut TestAppContext) {
    let server = TestServer::new(Arc::new(SystemClock));
    let secrets = Arc::new(MemorySecrets::default());
    let client = Client::new(ClientOptions {
        server: "https://sync.invalid".parse().unwrap(),
        device: computer(),
        transport: Arc::new(server.clone()),
        secrets: secrets.clone(),
        clock: Arc::new(SystemClock),
    });
    let password = Password::new("correct horse battery".to_owned());
    client.register(OWN, &password, "").unwrap();
    let services = SyncServices {
        official: Some("https://sync.invalid".parse().unwrap()),
        plans: None,
        device: computer(),
        transport: Arc::new(server.clone()),
        secrets,
        clock: Arc::new(SystemClock),
    };
    let window = open(Some(services), cx);
    let vault = window.vault(cx);
    let sync = cx.update(|cx| VaultSync::of(&vault, cx));
    until("the sync settings", cx, |cx| {
        sync.read_with(cx, |sync, _| sync.link().is_some())
    });
    let graph = show(&window, cx);
    assert!(names(&graph, cx).contains("Salaries"));

    let choice = RemoteChoice::New {
        name: "Notes".to_owned(),
        mode: EncryptionMode::EndToEnd,
    };
    let linked = sync.update(cx, |sync, cx| sync.turn_on(choice, cx));
    cx.spawn(async move |_| linked.await.unwrap()).detach();
    until("the vault on the server", cx, |cx| {
        sync.read_with(cx, |sync, _| sync.overview().is_some())
    });
    let access = Access::Limited {
        base: AccessLevel::Edit,
        rules: vec![AccessRule {
            path: "Closed/".to_owned(),
            level: AccessLevel::None,
        }],
    };
    let id = sync.read_with(cx, |sync, _| sync.link().unwrap().vault.clone().unwrap());
    server.set_access(&id, OWN, access);
    until("the new access", cx, |cx| {
        sync.read_with(cx, |sync, _| !sync.sees_everything())
    });
    until("a graph without the name", cx, |cx| {
        graph.read_with(cx, |graph, _| graph.is_still() && graph.graph().is_some())
    });
    assert_eq!(names(&graph, cx), "Alone.md Ideas.md Plan.md");
}
