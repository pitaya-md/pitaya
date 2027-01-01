#![allow(
    clippy::unwrap_used,
    reason = "helpers outside #[test] functions unwrap too"
)]

use std::{
    collections::BTreeMap,
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use css::Color;
use gpui::{Entity, TestAppContext};
use graph::NodeKind;
use graph_ui::{GraphTab, Group, LocalLinks, Options};
use pretty_assertions::assert_eq;
use secrets::{MemorySecrets, Password};
use sync::{Access, AccessLevel, AccessRule, wire::EncryptionMode};
use sync_client::{Client, ClientOptions, DeviceInfo, SystemClock};
use sync_test_server::TestServer;
use sync_ui::{RemoteChoice, SyncServices, VaultSync};
use test_window::TestWindow;
use workspace::{AppStore, Commands, Item};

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
        let options = Options {
            search: text.to_owned(),
            ..Options::default()
        };
        graph.update(cx, |graph, cx| graph.set_options(options, cx));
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

#[gpui::test]
fn a_local_graph_stays_beside_the_note_and_follows_it(cx: &mut TestAppContext) {
    let window = open(None, cx);
    window.open_note("Ideas.md", cx);
    let run = |id: &str, cx: &mut TestAppContext| {
        window.update(cx, |_, window, cx| {
            let command = Commands::get(id, cx).unwrap();
            window.dispatch_action(command.action().boxed_clone(), cx);
        });
        cx.run_until_parked();
    };
    run("view.local-graph", cx);
    let panes = |cx: &TestAppContext| {
        let workspace = window.workspace(cx);
        workspace.read_with(cx, |workspace, _| workspace.panes().count())
    };
    assert_eq!(panes(cx), 2);
    let graph = window.workspace(cx).read_with(cx, |workspace, cx| {
        let item = workspace.pane().read(cx).active_item().unwrap();
        item.downcast::<GraphTab>().unwrap()
    });
    let shown = |cx: &mut TestAppContext| {
        until("a graph that is still", cx, |cx| {
            graph.read_with(cx, |graph, _| graph.is_still() && graph.graph().is_some())
        });
        names(&graph, cx)
    };
    assert_eq!(shown(cx), "Ideas.md Plan.md");
    let links = LocalLinks {
        depth: 2,
        incoming: false,
        ..LocalLinks::default()
    };
    graph.update(cx, |graph, cx| graph.set_local_links(links, cx));
    assert_eq!(shown(cx), "Ideas.md");

    window.update(cx, |workspace, window, cx| {
        let note = workspace.panes().next().unwrap().clone();
        workspace.enter_pane(&note, window, cx);
    });
    window.open_note("Plan.md", cx);
    assert_eq!(shown(cx), "Ideas.md Plan.md Salaries");
    let moved = window.update(cx, |workspace, window, cx| {
        let [from, to] = ["Plan.md", "Goals.md"].map(test_window::vault_path);
        workspace.move_file(from, to, window, cx)
    });
    cx.spawn(async move |_| assert!(moved.await)).detach();
    until("the new name", cx, |cx| {
        graph.read_with(cx, |graph, _| graph.note().unwrap().as_str() == "Goals.md")
    });
    assert_eq!(shown(cx), "Goals.md Ideas.md Salaries");
    run("view.local-graph", cx);
    assert_eq!(panes(cx), 2);

    let state = graph.read_with(cx, |graph, cx| graph.state(cx));
    assert_eq!(state["note"], "Goals.md");
    assert_eq!(state["links"]["depth"], 2);
}

#[gpui::test]
fn an_animation_grows_back_to_the_same_graph(cx: &mut TestAppContext) {
    let window = open(None, cx);
    let graph = show(&window, cx);
    let whole = names(&graph, cx);
    graph.update(cx, |graph, cx| graph.animate(cx));
    cx.run_until_parked();
    let first = names(&graph, cx);
    assert!(first.len() < whole.len(), "{first}");
    until("the end of the animation", cx, |cx| {
        // No screen asks a window of a test for the next frame.
        graph.update(cx, |_, cx| cx.notify());
        graph.read_with(cx, |graph, _| graph.is_still())
    });
    assert_eq!(names(&graph, cx), whole);
}

#[gpui::test]
fn the_first_group_that_has_a_note_colors_it_and_the_options_stay(cx: &mut TestAppContext) {
    let window = open(None, cx);
    let graph = show(&window, cx);
    let root = window
        .vault(cx)
        .read_with(cx, |vault, _| vault.vault().location().to_owned());
    let groups = ["file:plan", "", "line:x", "-milk"].map(|search| Group {
        search: search.to_owned(),
        color: Color::BLACK,
    });
    let options = Options {
        groups: groups.to_vec(),
        link_distance: 120.,
        ..Options::default()
    };
    graph.update(cx, |graph, cx| graph.set_options(options.clone(), cx));
    until("the groups", cx, |cx| {
        graph.read_with(cx, |graph, _| graph.is_still())
    });
    let groups = graph.read_with(cx, |graph, _| {
        let nodes = graph.graph().unwrap().nodes().iter().zip(0..);
        nodes
            .map(|(node, index)| (node.name.to_string(), graph.group(index)))
            .collect::<BTreeMap<_, _>>()
    });
    let expected = [
        ("Alone.md", None),
        ("Ideas.md", Some(3)),
        ("Plan.md", Some(0)),
        ("Salaries", None),
    ];
    assert_eq!(
        groups,
        expected
            .map(|(name, group)| (name.to_owned(), group))
            .into()
    );

    let saved = cx.update(|cx| AppStore::graph(&root, cx)).unwrap();
    assert_eq!(saved["linkDistance"], 120.);
    cx.update(|cx| AppStore::set_graph(&root, None, cx));
    cx.run_until_parked();
    let now = graph.read_with(cx, |graph, _| graph.options().clone());
    assert_eq!(now, Options::default());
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
        sync.read_with(cx, |sync, cx| sync.sees_everything(cx) == Some(false))
    });
    until("a graph without the name", cx, |cx| {
        graph.read_with(cx, |graph, _| graph.is_still() && graph.graph().is_some())
    });
    assert_eq!(names(&graph, cx), "Alone.md Ideas.md Plan.md");
}
