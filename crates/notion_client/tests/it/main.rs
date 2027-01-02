#![allow(
    clippy::unwrap_used,
    reason = "helpers outside #[test] functions unwrap too"
)]

mod notion;

use std::{collections::BTreeSet, fs, sync::Arc, time::Duration};

use jiff::{SignedDuration, Timestamp};
use notion::{Notion, block, id, page, row, text};
use notion_client::{
    Choice, Client, Download, Error, FileState, Id, Imports, ItemKind, Pace, Parent, Progress,
    Root, Summary,
};
use pretty_assertions::assert_eq;
use secrets::{MemorySecrets, SecretError, SecretStore};
use serde_json::{Value, json};
use tempfile::TempDir;
use zeroize::Zeroizing;

const KEY: &str = "ntn_very-secret";
const HOME: u32 = 1;
const PLAN: u32 = 2;
const TASKS: u32 = 3;
const TASKS_SOURCE: u32 = 4;

fn client(notion: &Arc<Notion>, key: &str) -> Client {
    let pace = Pace {
        between: Duration::ZERO,
        second: Duration::from_millis(1),
    };
    Client::new(notion.clone(), key, pace)
}

struct Place {
    folder: TempDir,
    secrets: Arc<MemorySecrets>,
    imports: Imports,
}

impl Place {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let secrets = Arc::new(MemorySecrets::default());
        let imports = Imports::new(folder.path().join("imports"), secrets.clone());
        Self {
            folder,
            secrets,
            imports,
        }
    }

    fn is_empty(&self) -> bool {
        let has_key = self.secrets.get("notion").unwrap().is_some();
        let has_folder = self.folder.path().join("imports/notion").exists();
        assert_eq!(has_key, has_folder);
        !has_folder
    }
}

fn home() -> Choice {
    Choice {
        roots: vec![Root::Page(id(HOME))],
        excluded: BTreeSet::new(),
    }
}

/// A page with a page, a database and files in it.
fn workspace() -> Arc<Notion> {
    let notion = Notion::new(KEY);
    notion.answer(&format!("pages/{}", id(HOME)), page(HOME, "Home"));
    notion.answer(&format!("pages/{}", id(PLAN)), page(PLAN, "Plan"));
    let picture =
        json!({"type": "file", "file": {"url": "https://files.test/one/cat%20a.png?secret=1"}});
    let elsewhere =
        json!({"type": "external", "external": {"url": "https://example.test/dog.png"}});
    let mut toggle = block(11, "toggle", text("More"));
    toggle["has_children"] = json!(true);
    notion.list(
        &format!("blocks/{}/children", id(HOME)),
        vec![
            block(10, "paragraph", text("Hello")),
            toggle,
            block(12, "image", picture),
            block(13, "image", elsewhere),
            block(TASKS, "child_database", json!({"title": "Tasks"})),
        ],
    );
    notion.list(
        &format!("blocks/{}/children", id(11)),
        vec![block(PLAN, "child_page", json!({"title": "Plan"}))],
    );
    notion.list(
        &format!("blocks/{}/children", id(PLAN)),
        vec![block(20, "paragraph", text("Later"))],
    );
    notion.answer(
        &format!("databases/{}", id(TASKS)),
        json!({
            "object": "database", "id": id(TASKS), "in_trash": false,
            "data_sources": [{"id": id(TASKS_SOURCE), "name": "Tasks"}],
        }),
    );
    notion.answer(
        &format!("data_sources/{}", id(TASKS_SOURCE)),
        json!({
            "object": "data_source", "id": id(TASKS_SOURCE),
            "properties": {
                "Name": {"id": "title", "type": "title"},
                "Next": {"id": "f%5C%3Ap", "type": "relation"},
            },
        }),
    );
    let rows = (100..103).map(|number| row(number, TASKS_SOURCE)).collect();
    notion.list(&format!("data_sources/{}/query", id(TASKS_SOURCE)), rows);
    for number in 100..103 {
        notion.list(&format!("blocks/{}/children", id(number)), Vec::new());
    }
    notion.list("views", vec![json!({"object": "view", "id": id(30)})]);
    notion.answer(
        &format!("views/{}", id(30)),
        json!({"object": "view", "id": id(30), "type": "board", "name": "By status"}),
    );
    notion.file("https://files.test/one/cat%20a.png?secret=1", b"cat");
    notion
}

fn run_all(download: &Download, client: &Client, progress: &Progress) -> Summary {
    let (summary, stopped) = download.run(client, progress);
    assert!(stopped.is_none(), "{stopped:?}");
    summary
}

#[test]
fn a_page_comes_with_all_that_is_inside_of_it() {
    let notion = workspace();
    notion.redirect(
        "https://files.test/one/cat%20a.png?secret=1",
        "https://other.test/moved",
    );
    notion.file("https://other.test/moved", b"cat");
    let many: Vec<_> = (0..130)
        .map(|number| json!({"id": id(1000 + number)}))
        .collect();
    let mut first = row(100, TASKS_SOURCE);
    first["properties"]["Next"] =
        json!({"id": "f%5C%3Ap", "type": "relation", "relation": &many[..25], "has_more": true});
    let rows = vec![first, row(101, TASKS_SOURCE), row(102, TASKS_SOURCE)];
    notion.list(&format!("data_sources/{}/query", id(TASKS_SOURCE)), rows);
    let many = many
        .into_iter()
        .map(|page| json!({"type": "relation", "relation": page}));
    notion.list(
        &format!("pages/{}/properties/f%5C%3Ap", id(100)),
        many.collect(),
    );

    let place = Place::new();
    let client = client(&notion, KEY);
    let progress = Progress::default();
    let download = place.imports.begin(&client, home(), &progress).unwrap();
    assert!(download.is_key_kept);
    let summary = run_all(&download, &client, &progress);

    assert_eq!(summary.problems, []);
    let pages = [HOME, PLAN, 100, 101, 102].map(id);
    assert_eq!(summary.pages, pages);
    assert_eq!(summary.databases, [id(TASKS)]);
    assert_eq!(
        (progress.pages(), progress.known(), progress.files()),
        (6, 6, 1)
    );

    let content = download.page(&id(HOME)).unwrap().unwrap().content.unwrap();
    assert_eq!(content.blocks.len(), 5);
    assert_eq!(content.blocks[1].children.len(), 1);
    let [picture] = &*content.files else {
        panic!("{:?}", content.files);
    };
    assert_eq!((&picture.of, &*picture.name), (&id(12), "cat a.png"));
    assert_eq!(fs::read(download.file(picture).unwrap()).unwrap(), b"cat");

    let database = download.database(&id(TASKS)).unwrap().unwrap();
    assert_eq!(database.sources[0].rows, [100, 101, 102].map(id));
    assert_eq!(database.views[0]["name"], "By status");
    let row = download.page(&id(100)).unwrap().unwrap();
    let next = row.page["properties"]["Next"]["relation"]
        .as_array()
        .unwrap()
        .len();
    assert_eq!(next, 130);

    let asked = notion.asked();
    assert!(!asked.iter().any(|(host, ..)| host == "example.test"));
    for (host, _, key) in &asked {
        let expected = (host == "api.notion.com").then_some(KEY);
        assert_eq!(key.as_deref(), expected, "{host}");
    }
    let query = asked.iter().find(|(_, path, _)| path.contains("/query?"));
    let (_, query, _) = query.unwrap();
    assert!(query.ends_with("filter_properties=title&filter_properties=f%5C%3Ap"));

    drop(download);
    place.imports.discard().unwrap();
    assert!(place.is_empty());
}

#[test]
fn what_was_unticked_stays_out_and_what_is_not_shared_is_told() {
    let notion = workspace();
    notion.refuse(&format!("pages/{}", id(PLAN)), 404, "object_not_found");
    let place = Place::new();
    let client = client(&notion, KEY);
    let progress = Progress::default();
    let mut choice = home();
    choice.excluded.insert(id(TASKS_SOURCE));
    let download = place.imports.begin(&client, choice, &progress).unwrap();
    let summary = run_all(&download, &client, &progress);
    assert_eq!(summary.pages, [id(HOME)]);
    assert_eq!(summary.databases, []);
    let [problem] = &*summary.problems else {
        panic!("{:?}", summary.problems);
    };
    assert_eq!(problem.id, id(PLAN));
    assert!(problem.reason.contains("choose ••• and then Connections"));
    assert_eq!(progress.pages(), progress.known());
}

#[test]
fn it_goes_on_where_it_stopped_with_the_same_connection_only() {
    let notion = workspace();
    let place = Place::new();
    let ours = client(&notion, KEY);
    let progress = Arc::new(Progress::default());
    let download = place.imports.begin(&ours, home(), &progress).unwrap();
    *notion.stop_at.lock() = Some((format!("blocks/{}/children", id(101)), progress.clone()));
    let (here, stopped) = download.run(&ours, &progress);
    assert!(matches!(stopped, Some(Error::Stopped)));
    // A row without its database has no place yet.
    let has_row = here
        .pages
        .iter()
        .any(|page| [100, 102].map(id).contains(page));
    assert!(here.pages.contains(&id(HOME)), "{here:?}");
    assert!(!has_row || here.databases == [id(TASKS)], "{here:?}");
    assert!(matches!(place.imports.discard(), Err(Error::InUse)));
    drop(download);
    *notion.stop_at.lock() = None;

    let begin = place.imports.begin(&ours, home(), &Progress::default());
    assert!(matches!(begin, Err(Error::Unfinished)));
    assert_eq!(place.imports.key().unwrap().unwrap().expose(), KEY);
    notion.keys.lock().insert("ntn_other".to_owned(), id(901));
    let theirs = client(&notion, "ntn_other");
    let progress = Progress::default();
    let resumed = place.imports.resume(&theirs, &progress);
    assert!(matches!(resumed, Err(Error::OtherAccount)));
    assert_eq!(place.imports.key().unwrap().unwrap().expose(), KEY);

    let mut edited = page(HOME, "Home");
    edited["last_edited_time"] = json!("2026-06-01T10:00:00.000Z");
    notion.answer(&format!("pages/{}", id(HOME)), edited);
    // A new key of the same connection.
    notion.keys.lock().insert("ntn_new".to_owned(), id(900));
    let ours = client(&notion, "ntn_new");
    let download = place.imports.resume(&ours, &progress).unwrap();
    assert_eq!(place.imports.key().unwrap().unwrap().expose(), "ntn_new");
    let summary = run_all(&download, &ours, &progress);
    assert_eq!(summary.pages.len(), 5);

    notion.forget();
    let progress = Progress::default();
    run_all(&download, &ours, &progress);
    let asked = notion.asked();
    let read_again = asked.iter().any(|(_, path, _)| path.contains("blocks/"));
    assert!(!read_again, "nothing changed: {asked:?}");
}

#[test]
fn a_stop_during_the_last_answer_is_not_lost() {
    let notion = Notion::new(KEY);
    notion.answer(&format!("pages/{}", id(HOME)), page(HOME, "Home"));
    notion.list(&format!("blocks/{}/children", id(HOME)), Vec::new());
    let place = Place::new();
    let client = client(&notion, KEY);
    let progress = Arc::new(Progress::default());
    let download = place.imports.begin(&client, home(), &progress).unwrap();
    *notion.stop_at.lock() = Some((format!("blocks/{}/children", id(HOME)), progress.clone()));
    let (_, stopped) = download.run(&client, &progress);
    assert!(matches!(stopped, Some(Error::Stopped)), "{stopped:?}");

    let summary = run_all(&download, &client, &Progress::default());
    assert_eq!(summary.pages, [id(HOME)]);
}

#[test]
fn limits_are_waited_for_and_a_refused_key_says_what_to_do() {
    let notion = workspace();
    *notion.busy.lock() = vec![(429, Some(20)), (529, None), (503, None)];
    let place = Place::new();
    let ours = client(&notion, KEY);
    let progress = Progress::default();
    let before = std::time::Instant::now();
    let download = place.imports.begin(&ours, home(), &progress).unwrap();
    assert!(before.elapsed() >= Duration::from_millis(20));
    assert_eq!(run_all(&download, &ours, &progress).pages.len(), 5);

    *notion.busy.lock() = vec![(429, Some(1)); 6];
    assert!(matches!(ours.account(&progress), Err(Error::Busy)));
    *notion.busy.lock() = Vec::new();

    for wrong in ["ntn_wrong-secret", "two\nlines", "ação"] {
        let client = client(&notion, wrong);
        let error = client.account(&progress).unwrap_err();
        let text = format!("{error} {error:?}");
        assert!(text.contains("Copy it again"), "{text}");
        assert!(!text.contains(wrong), "{text}");
    }
    for request in &*notion.printed.lock() {
        assert!(!request.contains("secret"), "{request}");
    }
}

#[test]
fn an_old_address_of_a_file_is_asked_for_again_and_a_lost_file_is_told() {
    let notion = workspace();
    let old = "https://files.test/one/cat%20a.png?secret=1";
    notion.files.lock().remove(old);
    let new = json!({"type": "file", "file": {"url": "https://files.test/new.png"}});
    notion.answer(&format!("blocks/{}", id(12)), block(12, "image", new));
    for is_lost in [false, true] {
        if !is_lost {
            notion.file("https://files.test/new.png", b"cat");
        } else {
            notion.files.lock().clear();
        }
        let place = Place::new();
        let client = client(&notion, KEY);
        let progress = Progress::default();
        let download = place.imports.begin(&client, home(), &progress).unwrap();
        run_all(&download, &client, &progress);
        let content = download.page(&id(HOME)).unwrap().unwrap().content.unwrap();
        let state = &content.files[0].state;
        assert_eq!(matches!(state, FileState::Failed(_)), is_lost, "{state:?}");
        assert!(!format!("{state:?}").contains("files.test"));
    }
}

#[test]
fn a_file_that_does_not_come_stops_nothing_and_is_asked_for_again() {
    let notion = workspace();
    let address = "https://files.test/one/cat%20a.png?secret=1";
    notion.broken.lock().insert(address.to_owned());
    let inside = format!("blocks/{}/children", id(11));
    notion.refuse(&inside, 404, "object_not_found");
    let place = Place::new();
    let client = client(&notion, KEY);
    let progress = Progress::default();
    let download = place.imports.begin(&client, home(), &progress).unwrap();
    let state = || {
        let content = download.page(&id(HOME)).unwrap().unwrap().content.unwrap();
        content.files[0].state.clone()
    };
    for _ in 0..2 {
        let summary = run_all(&download, &client, &progress);
        assert_eq!(summary.pages, [HOME, 100, 101, 102].map(id));
        let problems = summary.problems.iter().map(|problem| &problem.id);
        assert_eq!(problems.collect::<Vec<_>>(), [&id(11)]);
        assert!(matches!(state(), FileState::Failed(_)));
    }

    notion.broken.lock().clear();
    notion.answers.lock().remove(&inside);
    let summary = run_all(&download, &client, &progress);
    assert_eq!((summary.pages.len(), summary.problems.len()), (5, 0));
    assert!(matches!(state(), FileState::Here(_)));

    notion.broken.lock().insert(String::new());
    let (_, stopped) = download.run(&client, &progress);
    assert!(matches!(stopped, Some(Error::Unreachable(_))));
}

#[test]
fn more_rows_than_a_query_gives_come_with_the_next_one() {
    let notion = workspace();
    let query = format!("data_sources/{}/query", id(TASKS_SOURCE));
    *notion.most_rows.lock() = Some((query.clone(), 2));
    let rows = (100..105).map(|number| row(number, TASKS_SOURCE)).collect();
    notion.list(&query, rows);
    for number in 100..105 {
        notion.list(&format!("blocks/{}/children", id(number)), Vec::new());
    }
    let place = Place::new();
    let client = client(&notion, KEY);
    let progress = Progress::default();
    let download = place.imports.begin(&client, home(), &progress).unwrap();
    let summary = run_all(&download, &client, &progress);
    assert_eq!(summary.problems, []);
    let database = download.database(&id(TASKS)).unwrap().unwrap();
    assert_eq!(database.sources[0].rows, [100, 101, 102, 103, 104].map(id));
}

struct Locked;

impl SecretStore for Locked {
    fn get(&self, _: &str) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
        Err(SecretError("locked".to_owned()))
    }

    fn set(&self, _: &str, _: &[u8]) -> Result<(), SecretError> {
        Err(SecretError("locked".to_owned()))
    }

    fn delete(&self, _: &str) -> Result<(), SecretError> {
        Err(SecretError("locked".to_owned()))
    }
}

#[test]
fn an_import_that_nobody_goes_on_with_leaves_with_its_key() {
    let notion = workspace();
    let place = Place::new();
    let client = client(&notion, KEY);
    let progress = Progress::default();
    let imports = &place.imports;
    let now = Timestamp::now();
    let days = |days: i64| now + SignedDuration::from_hours(24 * days);

    let download = imports.begin(&client, home(), &progress).unwrap();
    imports.clean_up(days(30)).unwrap();
    assert!(!place.is_empty(), "it is in use");
    drop(download);
    imports.clean_up(days(6)).unwrap();
    assert!(!place.is_empty());
    imports.clean_up(days(8)).unwrap();
    assert!(place.is_empty());

    drop(imports.begin(&client, home(), &progress).unwrap());
    let folder = place.folder.path().join("imports/notion");
    fs::remove_file(folder.join("about.json")).unwrap();
    imports.clean_up(now).unwrap();
    assert!(place.is_empty(), "the app closed while it began");

    let locked = Imports::new(place.folder.path().join("locked"), Arc::new(Locked));
    locked.clean_up(now).unwrap();
    let download = locked.begin(&client, home(), &progress).unwrap();
    assert!(!download.is_key_kept);
    drop(download);
    assert!(matches!(locked.clean_up(days(8)), Err(Error::Keychain(_))));
    assert!(
        locked.unfinished().unwrap().is_some(),
        "the key could be there"
    );
}

#[test]
fn what_a_key_reaches_is_listed_with_its_place() {
    let notion = workspace();
    let results = json!([
        page(HOME, "Home"),
        row(100, TASKS_SOURCE),
        {
            "object": "data_source", "id": id(TASKS_SOURCE),
            "title": [{"type": "text", "plain_text": "Tasks"}],
            "parent": {"type": "database_id", "database_id": id(TASKS)},
            "database_parent": {"type": "page_id", "page_id": id(HOME)},
        },
        {"object": "something new", "id": id(77)},
    ]);
    let Value::Array(results) = results else {
        unreachable!();
    };
    notion.list("search", results);
    let items = client(&notion, KEY).items(&Progress::default()).unwrap();
    let items: Vec<(&Id, &str, &ItemKind, &Parent)> = items
        .iter()
        .map(|item| (&item.id, &*item.title, &item.kind, &item.parent))
        .collect();
    let database = ItemKind::Database {
        database: id(TASKS),
    };
    assert_eq!(
        items,
        [
            (&id(HOME), "Home", &ItemKind::Page, &Parent::Workspace),
            (
                &id(TASKS_SOURCE),
                "Tasks",
                &database,
                &Parent::Page(id(HOME))
            ),
            (
                &id(100),
                "Row 100",
                &ItemKind::Page,
                &Parent::Database(id(TASKS_SOURCE))
            ),
        ]
    );
}
