#![allow(
    clippy::unwrap_used,
    reason = "helpers outside #[test] functions unwrap too"
)]

use std::{
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use comments::{Comments, LOCAL_AUTHOR, Thread};
use comments_ui::{CommentsPanel, NoteComments};
use editor::Selection;
use gpui::{Entity, TestAppContext};
use pretty_assertions::assert_eq;
use secrets::{MemorySecrets, Password};
use sync::{Access, AccessLevel, AccessRule, wire::EncryptionMode};
use sync_client::{Client, ClientOptions, DeviceInfo, SystemClock};
use sync_test_server::TestServer;
use sync_ui::{RemoteChoice, SyncServices, VaultSync};
use test_window::{TestWindow, vault_path};
use workspace::Commands;

const NOTE: &str = "---\ntags: a\n---\nBuy milk today.\nSell milk tomorrow.\n";
const SIDECAR: &str = ".pitaya/comments/Plan.md.json";
const LATER: Duration = Duration::from_secs(2);

fn window(cx: &mut TestAppContext) -> TestWindow {
    let init = |cx: &mut gpui::App| {
        cx.set_app_identity("test", "Test");
        history_ui::init(cx).unwrap();
        sync_ui::init(cx).unwrap();
        comments_ui::init(cx).unwrap();
    };
    let window = TestWindow::new(&[("Plan.md", NOTE)], init, cx);
    window.open_note("Plan.md", cx);
    window
}

fn run(window: &TestWindow, command: &str, cx: &mut TestAppContext) {
    window.update(cx, |_, window, cx| {
        let action = Commands::get(command, cx).unwrap().action().boxed_clone();
        window.dispatch_action(action, cx);
    });
    cx.run_until_parked();
}

fn select(window: &TestWindow, text: &str, cx: &mut TestAppContext) {
    let start = window.text(cx).rfind(text).unwrap();
    window.update(cx, |workspace, _, cx| {
        let note = workspace.pane().read(cx).active_note().unwrap();
        let editor = note.read(cx).editor().clone();
        editor.update(cx, |editor, cx| {
            editor.set_selections(Selection::new(start, start + text.len()), cx);
        });
    });
}

fn insert(window: &TestWindow, place: usize, text: &str, cx: &mut TestAppContext) {
    let buffer = window
        .document(cx)
        .read_with(cx, |document, _| document.buffer().clone());
    buffer.update(cx, |buffer, cx| {
        buffer.edit([(place..place, text)], cx).unwrap();
    });
    cx.run_until_parked();
}

fn comment(window: &TestWindow, on: &str, text: &str, cx: &mut TestAppContext) {
    select(window, on, cx);
    run(window, "comments.add", cx);
    window.typed(text, cx);
    window.keys("enter", cx);
}

fn on_disk(window: &TestWindow, path: &str) -> Vec<Thread> {
    let text = window.on_disk(path).unwrap();
    let comments: Comments = serde_json::from_str(&text).unwrap();
    comments.threads.into_values().collect()
}

fn note(window: &TestWindow, cx: &TestAppContext) -> Entity<NoteComments> {
    window.workspace(cx).read_with(cx, |workspace, cx| {
        let panel = workspace.panel::<CommentsPanel>().unwrap();
        panel.read(cx).note().unwrap().clone()
    })
}

#[gpui::test]
fn a_conversation_about_a_part_of_a_note(cx: &mut TestAppContext) {
    let window = window(cx);
    select(&window, "milk", cx);
    run(&window, "comments.add", cx);
    window.typed("Oat", cx);
    window.keys("shift-enter", cx);
    window.typed("or soy?", cx);
    window.keys("enter", cx);

    let threads = on_disk(&window, SIDECAR);
    let anchor = &threads[0].anchor;
    assert_eq!(anchor.quote, "milk");
    let body = "Buy milk today.\nSell milk tomorrow.\n";
    let place = body.rfind("milk").unwrap();
    assert_eq!((anchor.from, anchor.to), (place, place + 4));
    let message = threads[0].messages()[0].clone();
    assert_eq!(message.body, "Oat\nor soy?");
    assert_eq!(message.author_id, LOCAL_AUTHOR);
    assert_eq!(window.text(cx), NOTE);

    window.click("comment-reply", cx);
    window.typed("Soy", cx);
    window.click("comment-submit", cx);
    window.click("comment-resolve", cx);
    let threads = on_disk(&window, SIDECAR);
    assert_eq!(threads[0].messages()[1].body, "Soy");
    assert!(threads[0].is_resolved());
    assert!(!window.shows("comment-reply", cx));
}

#[gpui::test]
fn threads_follow_their_text(cx: &mut TestAppContext) {
    let window = window(cx);
    comment(&window, "milk", "Oat?", cx);
    let start = window.text(cx).find("Buy").unwrap();
    insert(&window, start, "Call Ada. ", cx);
    cx.executor().advance_clock(LATER);
    cx.run_until_parked();

    let thread = on_disk(&window, SIDECAR).remove(0);
    let text = window.text(cx);
    let place = text.rfind("milk").unwrap();
    assert_eq!(thread.anchor.from, place - start);
    let shown = note(&window, cx).read_with(cx, |note, _| note.place(&thread.id));
    assert_eq!(shown, Some(place..place + 4));

    window
        .vault(cx)
        .update(cx, |vault, cx| {
            vault.rename(vault_path("Plan.md"), vault_path("Work/Plan.md"), cx)
        })
        .detach();
    cx.run_until_parked();
    window.rescan(cx);
    assert_eq!(window.on_disk(SIDECAR), None);
    let moved = on_disk(&window, ".pitaya/comments/Work/Plan.md.json");
    assert_eq!(moved, [thread]);
    let shown = note(&window, cx).read_with(cx, |note, _| note.threads().len());
    assert_eq!(shown, 1);
}

#[gpui::test]
fn deleted_text_gets_its_comment_back_with_an_undo(cx: &mut TestAppContext) {
    let window = window(cx);
    comment(&window, "milk", "Oat?", cx);
    let written = on_disk(&window, SIDECAR);
    let place = window.text(cx).rfind("milk").unwrap();
    let shown =
        |cx: &TestAppContext| note(&window, cx).read_with(cx, |note, _| note.place(&written[0].id));

    let buffer = window
        .document(cx)
        .read_with(cx, |document, _| document.buffer().clone());
    buffer.update(cx, |buffer, cx| {
        buffer.edit([(place..place + 4, "")], cx).unwrap();
    });
    cx.executor().advance_clock(LATER);
    cx.run_until_parked();
    assert_eq!(shown(cx), None);
    assert_eq!(on_disk(&window, SIDECAR), written);

    buffer.update(cx, |buffer, cx| {
        buffer.undo(cx);
    });
    cx.executor().advance_clock(LATER);
    cx.run_until_parked();
    assert_eq!(window.text(cx), NOTE);
    assert_eq!(shown(cx), Some(place..place + 4));
    assert_eq!(on_disk(&window, SIDECAR), written);
}

#[gpui::test]
fn a_new_note_does_not_get_the_comments_of_a_deleted_one(cx: &mut TestAppContext) {
    let window = window(cx);
    comment(&window, "milk", "Oat?", cx);
    let written = on_disk(&window, SIDECAR);
    let vault = window.vault(cx);
    let trashed = vault.update(cx, |vault, cx| vault.trash(vault_path("Plan.md"), cx));
    cx.run_until_parked();
    let id = cx.foreground_executor().block_test(trashed).unwrap();
    assert_eq!(window.on_disk(SIDECAR), None);

    vault
        .update(cx, |vault, cx| {
            vault.create_file(vault_path("Plan.md"), NOTE.into(), cx)
        })
        .detach();
    cx.run_until_parked();
    window.open_note("Plan.md", cx);
    let threads = note(&window, cx).read_with(cx, |note, _| note.threads().len());
    assert_eq!(threads, 0);

    window.update(cx, |workspace, window, cx| {
        workspace.restore(id, window, cx).detach();
    });
    cx.run_until_parked();
    let restored = ".pitaya/comments/Plan 2.md.json";
    assert_eq!(on_disk(&window, restored), written);
    let threads = note(&window, cx).read_with(cx, |note, _| note.threads().len());
    assert_eq!(threads, 1);
}

#[gpui::test]
fn a_comment_that_cannot_be_saved_stays_in_its_field(cx: &mut TestAppContext) {
    let window = window(cx);
    select(&window, "milk", cx);
    run(&window, "comments.add", cx);
    window.typed("Oat?", cx);
    window.write_outside(SIDECAR, "{ not json", cx);
    window.keys("enter", cx);
    assert_eq!(window.on_disk(SIDECAR).as_deref(), Some("{ not json"));
    assert!(window.shows("comment-field", cx));

    window.write_outside(SIDECAR, "{}", cx);
    window.keys("enter", cx);
    assert_eq!(on_disk(&window, SIDECAR)[0].messages()[0].body, "Oat?");
    assert!(!window.shows("comment-field", cx));
}

const OWN: &str = "ada@example.org";
fn computer() -> DeviceInfo {
    DeviceInfo {
        name: "Computer".to_owned(),
        kind: "macos".to_owned(),
    }
}

fn registered(server: &TestServer, email: &str, secrets: Arc<MemorySecrets>) -> String {
    let client = Client::new(ClientOptions {
        server: "https://sync.invalid".parse().unwrap(),
        device: computer(),
        transport: Arc::new(server.clone()),
        secrets,
        clock: Arc::new(SystemClock),
    });
    let password = Password::new("correct horse battery".to_owned());
    let signed_in = client.register(email, &password, "").unwrap();
    signed_in.account.user_id.to_string()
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

/// A window whose vault syncs with `server`.
fn synced(
    server: &TestServer,
    secrets: Arc<MemorySecrets>,
    cx: &mut TestAppContext,
) -> (TestWindow, Entity<VaultSync>) {
    let services = SyncServices {
        official: Some("https://sync.invalid".parse().unwrap()),
        plans: None,
        device: computer(),
        transport: Arc::new(server.clone()),
        secrets,
        clock: Arc::new(SystemClock),
    };
    let init = |cx: &mut gpui::App| {
        cx.set_app_identity("test", "Test");
        cx.set_global(services);
        history_ui::init(cx).unwrap();
        sync_ui::init(cx).unwrap();
        comments_ui::init(cx).unwrap();
    };
    let window = TestWindow::new(
        &[
            ("Plan.md", NOTE),
            ("Other.md", "Text\n"),
            (
                ".pitaya/app.json",
                r#"{"tasks":{"quietHoursEnabled":false}}"#,
            ),
        ],
        init,
        cx,
    );
    let sync = window.vault(cx);
    let sync = cx.update(|cx| VaultSync::of(&sync, cx));
    until("the sync settings", cx, |cx| {
        sync.read_with(cx, |sync, _| sync.link().is_some())
    });
    let linked = sync.update(cx, |sync, cx| {
        sync.turn_on(
            RemoteChoice::New {
                name: "Notes".to_owned(),
                mode: EncryptionMode::EndToEnd,
            },
            cx,
        )
    });
    cx.spawn(async move |_| linked.await.unwrap()).detach();
    until("the vault on the server", cx, |cx| {
        sync.read_with(cx, |sync, _| sync.overview().is_some())
    });
    (window, sync)
}

#[gpui::test]
fn comments_that_would_be_open_to_everyone_say_that_they_wait(cx: &mut TestAppContext) {
    let server = TestServer::new(Arc::new(SystemClock));
    let secrets = Arc::new(MemorySecrets::default());
    registered(&server, OWN, secrets.clone());
    let (window, sync) = synced(&server, secrets, cx);
    let vault = sync.read_with(cx, |sync, _| sync.link().unwrap().vault.clone().unwrap());
    window.open_note("Plan.md", cx);
    let rule = AccessRule {
        path: "Plan.md".to_owned(),
        level: AccessLevel::Edit,
    };
    let access = Access::Limited {
        base: AccessLevel::Edit,
        rules: vec![rule],
    };
    server.set_access(&vault, OWN, access);
    comment(&window, "milk", "Only for some", cx);
    let note = note(&window, cx);
    until("the reason", cx, |cx| {
        note.read_with(cx, |note, cx| note.waiting(cx).is_some())
    });
    assert_eq!(on_disk(&window, SIDECAR).len(), 1);
    let sent = server.files(&vault);
    assert!(sent.iter().all(|(path, _)| path != SIDECAR));
}
