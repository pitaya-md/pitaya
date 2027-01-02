//! The import from an account of Notion, which is in memory here.

use std::{
    fs,
    io::Cursor,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

use exchange_ui::NotionServices;
use gpui::{App, TestAppContext};
use notion_client::{Answer, Client, Imports, Pace, Request, Web};
use pretty_assertions::assert_eq;
use secrets::{MemorySecrets, SecretStore};
use serde_json::{Value, json};
use test_window::TestWindow;

const KEY: &str = "ntn_right";
const HOME: &str = "00000000000000000000000000000001";
const DIARY: &str = "00000000000000000000000000000002";

#[derive(Default)]
struct Notion {
    /// Whether it took the key back once.
    has_refused: AtomicBool,
}

fn page(id: &str, title: &str) -> Value {
    json!({
        "object": "page", "id": id, "in_trash": false, "last_edited_time": "2026-07-06T20:25:00.000Z",
        "parent": {"type": "workspace", "workspace": true}, "cover": null, "icon": null,
        "properties": {"Name": {"id": "title", "type": "title", "title": [
            {"type": "text", "plain_text": title, "text": {"content": title}},
        ]}},
    })
}

fn list(items: &[Value]) -> Value {
    json!({"object": "list", "results": items, "has_more": false, "next_cursor": null})
}

impl Web for Notion {
    fn send(&self, request: &Request) -> Result<Answer, String> {
        let path = request.url().path().strip_prefix("/v1/").unwrap();
        let text = json!([{"type": "text", "plain_text": "Hi", "text": {"content": "Hi"}}]);
        let block = json!({
            "object": "block", "id": "00000000000000000000000000000003", "type": "paragraph",
            "has_children": false, "paragraph": {"rich_text": text},
        });
        let (status, answer) = match path {
            _ if request.key().map(|key| key.expose()) != Some(KEY) => (
                401,
                json!({"code": "unauthorized", "message": "API token is invalid."}),
            ),
            "users/me" => (
                200,
                json!({"object": "user", "id": "00000000000000000000000000000009", "type": "bot",
                    "bot": {"workspace_id": "w", "workspace_name": "Ada's Notion"}}),
            ),
            "users" => (200, list(&[])),
            "search" => (200, list(&[page(HOME, "Home"), page(DIARY, "Diary")])),
            _ if path == format!("pages/{HOME}") => (200, page(HOME, "Home")),
            _ if path == format!("blocks/{HOME}/children")
                && !self.has_refused.swap(true, Ordering::Relaxed) =>
            {
                (
                    401,
                    json!({"code": "unauthorized", "message": "API token is invalid."}),
                )
            }
            _ if path == format!("blocks/{HOME}/children") => (200, list(&[block])),
            _ => (404, json!({"code": "object_not_found", "message": path})),
        };
        Ok(Answer {
            status,
            retry_after: None,
            location: None,
            body: Box::new(Cursor::new(serde_json::to_vec(&answer).unwrap())),
        })
    }
}

fn client(notion: Arc<Notion>, key: &str) -> Client {
    let pace = Pace {
        between: Duration::ZERO,
        second: Duration::from_millis(1),
    };
    Client::new(notion, key, pace)
}

/// The download runs on threads of its own.
fn wait_for(name: &'static str, window: &TestWindow, cx: &mut TestAppContext) {
    for _ in 0..500 {
        cx.run_until_parked();
        if window.shows(name, cx) {
            return;
        }
        cx.executor().advance_clock(Duration::from_millis(50));
        thread::sleep(Duration::from_millis(10));
    }
    panic!("{name} does not show");
}

fn wait_for_result(window: &TestWindow, cx: &mut TestAppContext) {
    for _ in 0..500 {
        cx.run_until_parked();
        super::run("import.show-result", window, cx);
        if window.shows("import.done", cx) {
            return;
        }
        cx.executor().advance_clock(Duration::from_millis(50));
        thread::sleep(Duration::from_millis(10));
    }
    panic!("the import does not end");
}

#[gpui::test]
fn an_account_of_notion_becomes_a_folder_of_notes(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let folder = tempfile::tempdir().unwrap();
    let secrets = Arc::new(MemorySecrets::default());
    // What the app left behind when it closed before the import had a beginning.
    fs::create_dir(folder.path().join("notion")).unwrap();
    secrets.set("notion", b"ntn_old").unwrap();
    let imports = Arc::new(Imports::new(folder.path().to_owned(), secrets.clone()));
    let notion = Arc::new(Notion::default());
    let services = NotionServices {
        imports: imports.clone(),
        connect: Arc::new(move |key| client(notion.clone(), key)),
    };
    let init = move |cx: &mut App| {
        cx.set_global(services);
        super::init(cx);
    };
    let window = TestWindow::new(&[("a.md", "mine")], init, cx);
    cx.run_until_parked();
    assert!(!folder.path().join("notion").exists());
    assert_eq!(secrets.get("notion").unwrap(), None);

    super::run("import.notion", &window, cx);
    window.click("notion.account", cx);
    window.click("notion.next", cx);
    window.typed("ntn_wrong", cx);
    window.click("notion.use-key", cx);
    wait_for("notion.key", &window, cx);
    assert_eq!(secrets.get("notion").unwrap(), None);
    window.typed(KEY, cx);
    window.click("notion.use-key", cx);
    wait_for("notion.pages", &window, cx);
    // By name, so the first is the diary. It is not chosen, and Notion would not give it.
    window.click("notion.page-0", cx);
    window.click("notion.download", cx);
    wait_for_result(&window, cx);
    assert_eq!(window.on_disk("Notion/Home.md"), None);
    assert!(imports.key().unwrap().is_some());
    window.keys("escape", cx);

    super::run("import.notion", &window, cx);
    window.click("notion.forget-key", cx);
    wait_for("notion.resume", &window, cx);
    assert_eq!(secrets.get("notion").unwrap(), None);
    window.click("notion.resume", cx);
    wait_for("notion.key", &window, cx);
    window.typed(KEY, cx);
    window.keys("enter", cx);
    for _ in 0..500 {
        cx.run_until_parked();
        if imports.unfinished().unwrap().is_none() {
            break;
        }
        cx.executor().advance_clock(Duration::from_millis(50));
        thread::sleep(Duration::from_millis(10));
    }
    cx.run_until_parked();

    assert_eq!(window.on_disk("Notion/Home.md").unwrap(), "Hi\n");
    assert_eq!(window.on_disk("Notion/Diary.md"), None);
    assert_eq!(secrets.get("notion").unwrap(), None);
    assert_eq!(imports.unfinished().unwrap(), None);
}
