use std::{cell::RefCell, io::Read, rc::Rc, sync::Arc, time::Duration};

use flate2::read::GzDecoder;
use gpui::{
    Entity, InputEvent as _, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, Pixels, Point,
    TestAppContext, VisualTestContext, px, size,
};
use plugin_host::PluginKind;
use plugin_ui::{PluginPackage, Plugins};
use pretty_assertions::assert_eq;
use secrets::{MemorySecrets, Password};
use serde_json::Value;
use sharing_ui::{NotChanged, PublicLinks, PublishView};
use sync::{ShareKey, SyncPath};
use sync_client::{PublicLink, SettingsChange, SystemClock, VaultFiles, VaultKeyAccess};
use sync_test_server::{TestClock, TestServer};
use test_window::vault_path;

use crate::{NOTE, OWNER, Owner, PASSWORD, client, press, until};

const TEXT: &str = "---\nsalary: 10\ntags: [work]\n---\n# Goals\n\n![[sun.png]] ![[sun.png|80]] \
                    %%not yet%% [[#Goals]] [[Layoffs/May|the plan]] ![[Private/face.png|Face]] \
                    [run](javascript:run) <img src=x onerror=run()> ![](https://a.example/b.png)\n";
const PICTURE: &[u8] = b"\x89PNG\r\n\x1a\n";

/// What a browser shows that has nothing but the link.
pub fn opened(server: &TestServer, link: &str) -> Option<Value> {
    let (url, key) = link.split_once("#k=")?;
    let page = server.page(url)?;
    let page = ShareKey::from_base64url(key).unwrap().open(&page).unwrap();
    let mut text = String::new();
    GzDecoder::new(&*page).read_to_string(&mut text).unwrap();
    Some(serde_json::from_str(&text).unwrap())
}

pub fn write(owner: &Owner, text: &str, cx: &TestAppContext) {
    let vault = owner
        .window
        .vault(cx)
        .read_with(cx, |open, _| open.vault().clone());
    let note = vault_path(NOTE);
    let base = vault.read(&note).unwrap().revision;
    vault.edit(&note, base, text).unwrap();
}

fn shown(links: &Entity<PublicLinks>, path: &str, cx: &VisualTestContext) -> Option<String> {
    links.read_with(cx, |links, _| {
        let link = links.link(&vault_path(path))?.link.as_ref()?;
        Some(link.expose().to_owned())
    })
}

#[gpui::test]
fn a_published_note_follows_its_changes_until_it_is_stopped(cx: &mut TestAppContext) {
    let server = TestServer::new(Arc::new(SystemClock));
    let owner = Owner::new(&server, cx);
    let open = owner.window.vault(cx);
    let vault = open.read_with(cx, |open, _| open.vault().clone());
    vault.create(&vault_path("sun.png"), PICTURE).unwrap();
    vault
        .create(&vault_path("Private/face.png"), PICTURE)
        .unwrap();
    owner
        .sync
        .update(cx, |sync, cx| sync.exclude("Private", cx));
    write(&owner, TEXT, cx);
    until("the note on the server", cx, |_| {
        server.files(&owner.vault).len() == 2
    });

    let links = cx.update(|cx| PublicLinks::of(&open, cx));
    let sync = owner.sync.clone();
    let (_view, view_cx) =
        cx.add_window_view(|_, cx| PublishView::new(links.clone(), &sync, vault_path(NOTE), cx));
    view_cx.simulate_resize(size(px(700.), px(700.)));
    until("the answer of the server", view_cx, |cx| {
        links.read_with(cx, |links, _| links.is_offered())
    });
    press("publish.switch", view_cx);
    until("the link", view_cx, |cx| {
        links.read_with(cx, |links, _| links.link(&vault_path(NOTE)).is_some())
    });
    let link = shown(&links, NOTE, view_cx).unwrap();
    let page = opened(&server, &link).unwrap();
    assert_eq!(page["title"], "Plan");
    assert_eq!(page["tags"], serde_json::json!(["work"]));
    assert_eq!(page["attachments"].as_array().unwrap().len(), 1);
    let html = page["html"].as_str().unwrap();
    assert_eq!(html.matches("src=\"pitaya-attachment:0\"").count(), 2);
    for hidden in [
        "salary",
        "not yet",
        "Layoffs",
        "Private",
        "javascript",
        "onerror",
        "<img src=x",
    ] {
        assert!(!page.to_string().contains(hidden), "{hidden} is in {page}");
    }
    let (_, key) = link.split_once("#k=").unwrap();
    assert!(!server.has_seen(key));

    write(&owner, "Another plan\n", view_cx);
    until("the new page", view_cx, |cx| {
        cx.executor().advance_clock(Duration::from_secs(1));
        opened(&server, &link).unwrap()["markdown"] == "Another plan\n"
    });

    vault
        .rename(&vault_path(NOTE), &vault_path("Secret/Goal.md"))
        .unwrap();
    until("the link under the new name", view_cx, |cx| {
        cx.executor().advance_clock(Duration::from_secs(1));
        links.read_with(cx, |links, _| {
            links.link(&vault_path("Secret/Goal.md")).is_some()
        })
    });
    let stopped = links.update(view_cx, |links, cx| {
        let link = links.link(&vault_path("Secret/Goal.md")).unwrap().clone();
        links.stop(&link, cx)
    });
    view_cx
        .spawn(async move |_| stopped.await.unwrap())
        .detach();
    until("the stop", view_cx, |_| opened(&server, &link).is_none());
}

fn press_and_close(position: Point<Pixels>, view_cx: &mut VisualTestContext) {
    view_cx.update(|window, cx| {
        let (button, modifiers) = (MouseButton::Left, Modifiers::none());
        let down = MouseDownEvent {
            button,
            modifiers,
            position,
            click_count: 1,
            first_mouse: false,
        };
        let up = MouseUpEvent {
            button,
            modifiers,
            position,
            click_count: 1,
        };
        window.dispatch_event(down.to_platform_input(), cx);
        window.dispatch_event(up.to_platform_input(), cx);
        window.remove_window();
    });
}

#[gpui::test]
fn a_person_hears_that_a_note_was_not_published_after_the_dialog_closed(cx: &mut TestAppContext) {
    let server = TestServer::new(Arc::new(SystemClock));
    let owner = Owner::new(&server, cx);
    let open = owner.window.vault(cx);
    until("the note on the server", cx, |_| {
        server.files(&owner.vault).len() == 1
    });
    let links = cx.update(|cx| PublicLinks::of(&open, cx));
    let problems = Rc::new(RefCell::new(Vec::new()));
    let heard = problems.clone();
    cx.update(|cx| {
        cx.subscribe(&links, move |_, NotChanged(problem), _| {
            heard.borrow_mut().push(problem.clone());
        })
        .detach();
    });
    let sync = owner.sync.clone();
    let (view, view_cx) =
        cx.add_window_view(|_, cx| PublishView::new(links.clone(), &sync, vault_path(NOTE), cx));
    view_cx.simulate_resize(size(px(700.), px(700.)));
    until("the answer of the server", view_cx, |cx| {
        links.read_with(cx, |links, _| links.is_offered())
    });
    view_cx.update(|window, _| window.refresh());
    let position = view_cx.debug_bounds("publish.switch").unwrap().center();
    let files = sync.read_with(view_cx, |sync, _| sync.files().unwrap());
    let change = SettingsChange {
        allow_public_links: Some(false),
        ..SettingsChange::default()
    };
    files.client().change_vault(files.vault(), &change).unwrap();
    drop(view);
    press_and_close(position, view_cx);

    until("the problem", cx, |_| problems.borrow().len() == 1);
    assert!(links.read_with(cx, |links, _| links.link(&vault_path(NOTE)).is_none()));
}

#[gpui::test]
fn a_note_is_published_when_the_dialog_closes_at_once(cx: &mut TestAppContext) {
    let server = TestServer::new(Arc::new(SystemClock));
    let owner = Owner::new(&server, cx);
    let open = owner.window.vault(cx);
    until("the note on the server", cx, |_| {
        server.files(&owner.vault).len() == 1
    });
    let links = cx.update(|cx| PublicLinks::of(&open, cx));
    let sync = owner.sync.clone();
    let (view, view_cx) =
        cx.add_window_view(|_, cx| PublishView::new(links.clone(), &sync, vault_path(NOTE), cx));
    view_cx.simulate_resize(size(px(700.), px(700.)));
    until("the answer of the server", view_cx, |cx| {
        links.read_with(cx, |links, _| links.is_offered())
    });
    view_cx.update(|window, _| window.refresh());
    let position = view_cx.debug_bounds("publish.switch").unwrap().center();

    let closed = view.downgrade();
    drop(view);
    press_and_close(position, view_cx);

    until("the link", cx, |cx| {
        links.read_with(cx, |links, _| links.link(&vault_path(NOTE)).is_some())
    });
    closed.assert_released();
}

#[gpui::test]
fn a_public_page_has_the_texts_that_a_plugin_shows(cx: &mut TestAppContext) {
    let server = TestServer::new(Arc::new(SystemClock));
    let owner = Owner::new(&server, cx);
    let open = owner.window.vault(cx);
    write(&owner, "Home -> **work** `a -> b`\n", cx);
    until("the note on the server", cx, |_| {
        server.files(&owner.vault).len() == 1
    });
    let manifest = include_str!("../../../plugin_host/tests/fixtures/smart-typography.json");
    let source = include_str!("../../../plugin_host/tests/fixtures/smart-typography.js");
    let package = PluginPackage {
        kind: PluginKind::Pitaya,
        manifest: serde_json::from_str(manifest).unwrap(),
        source: source.to_owned(),
        styles: None,
        folder: vault_path(".pitaya/plugins/smart-typography"),
    };
    let plugins = cx.update(|cx| Plugins::of(&open, cx));
    plugins.update(cx, |plugins, cx| plugins.start(package, cx));

    let links = cx.update(|cx| PublicLinks::of(&open, cx));
    until("the answer of the server", cx, |cx| {
        links.read_with(cx, |links, _| links.is_offered())
    });
    let published = links.update(cx, |links, cx| links.publish(&vault_path(NOTE), cx));
    cx.spawn(async move |_| published.await.unwrap()).detach();
    until("the link", cx, |cx| {
        cx.executor().advance_clock(Duration::from_millis(100));
        links.read_with(cx, |links, _| links.link(&vault_path(NOTE)).is_some())
    });
    let link = links.read_with(cx, |links, _| {
        let link = links.link(&vault_path(NOTE)).unwrap().link.as_ref();
        link.unwrap().expose().to_owned()
    });
    let page = opened(&server, &link).unwrap();
    let html = page["html"].as_str().unwrap();
    assert!(html.contains("Home → <strong>work</strong>"), "{html}");
    assert!(html.contains("a -&gt; b"), "{html}");

    write(&owner, "Work -> home\n", cx);
    until("the new page", cx, |cx| {
        cx.executor().advance_clock(Duration::from_secs(1));
        opened(&server, &link).unwrap()["markdown"] == "Work → home\n"
    });
}

/// Lets the app do what it does by itself in a few minutes.
pub fn wait_long(cx: &mut TestAppContext) {
    for _ in 0..40 {
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// The link of the note, which Ada published from another computer.
fn published_by_ada(owner: &Owner, cx: &mut TestAppContext) -> (Entity<PublicLinks>, String) {
    let files = owner.sync.read_with(cx, |sync, _| sync.files().unwrap());
    let path: SyncPath = NOTE.parse().unwrap();
    let page = br#"{"v":1,"markdown":"The plan","author":"Ada"}"#;
    let link = files.publish(&path, page, None).unwrap().link.unwrap();
    let open = owner.window.vault(cx);
    let links = cx.update(|cx| PublicLinks::of(&open, cx));
    links.update(cx, PublicLinks::refresh);
    until("the link", cx, |cx| {
        links.read_with(cx, |links, _| links.link(&vault_path(NOTE)).is_some())
    });
    wait_long(cx);
    (links, link.expose().to_owned())
}

#[gpui::test]
fn a_page_gets_only_what_was_synced_and_keeps_its_author(cx: &mut TestAppContext) {
    let server = TestServer::new(Arc::new(SystemClock));
    let owner = Owner::new(&server, cx);
    until("the note on the server", cx, |_| {
        server.files(&owner.vault).len() == 1
    });
    let (_links, link) = published_by_ada(&owner, cx);

    write(&owner, "Synced\n", cx);
    until("the upload", cx, |_| {
        server.all_versions(&owner.vault).len() == 2
    });
    owner.sync.update(cx, |sync, cx| sync.toggle_paused(cx));
    until("the pause", cx, |cx| {
        owner.sync.read_with(cx, |sync, _| sync.is_paused())
    });
    write(&owner, "Only here\n", cx);
    wait_long(cx);
    let page = opened(&server, &link).unwrap().to_string();
    assert!(!page.contains("Only here"), "{page}");

    owner.sync.update(cx, |sync, cx| sync.toggle_paused(cx));
    until("the page of the synced note", cx, |cx| {
        cx.executor().advance_clock(Duration::from_secs(1));
        opened(&server, &link).unwrap()["markdown"] == "Only here\n"
    });
    assert_eq!(opened(&server, &link).unwrap()["author"], "Ada");
}

#[gpui::test]
fn a_note_that_takes_the_name_of_a_public_one_stays_private(cx: &mut TestAppContext) {
    let server = TestServer::new(Arc::new(SystemClock));
    let owner = Owner::new(&server, cx);
    until("the note on the server", cx, |_| {
        server.files(&owner.vault).len() == 1
    });
    let (links, link) = published_by_ada(&owner, cx);
    let vault = owner
        .window
        .vault(cx)
        .read_with(cx, |open, _| open.vault().clone());

    owner.sync.update(cx, |sync, cx| sync.toggle_paused(cx));
    until("the pause", cx, |cx| {
        owner.sync.read_with(cx, |sync, _| sync.is_paused())
    });
    let moved = vault_path("Secret/Public.md");
    vault.rename(&vault_path(NOTE), &moved).unwrap();
    vault.create(&vault_path(NOTE), b"Private\n").unwrap();
    owner.sync.update(cx, |sync, cx| sync.toggle_paused(cx));
    until("the link under the new name", cx, |cx| {
        cx.executor().advance_clock(Duration::from_secs(1));
        links.read_with(cx, |links, _| links.link(&moved).is_some())
    });
    until("both notes on the server", cx, |_| {
        server.files(&owner.vault).len() == 2
    });
    wait_long(cx);
    let page = opened(&server, &link).unwrap().to_string();
    assert!(!page.contains("Private"), "{page}");
}

/// The note as another computer of the owner knows it.
struct Elsewhere {
    files: VaultFiles,
    link: PublicLink,
}

impl Elsewhere {
    fn new(
        server: &TestServer,
        owner: &Owner,
        links: &Entity<PublicLinks>,
        cx: &TestAppContext,
    ) -> Self {
        let client = client(server, Arc::new(MemorySecrets::default()));
        client
            .sign_in(OWNER, &Password::new(PASSWORD.to_owned()))
            .unwrap();
        let VaultKeyAccess::Open(key) = client.vault_key(&owner.vault).unwrap() else {
            panic!("the key of the vault does not open");
        };
        let link = links.read_with(cx, |links, _| {
            links.link(&vault_path(NOTE)).unwrap().clone()
        });
        Self {
            files: VaultFiles::new(client, owner.vault.clone(), key),
            link,
        }
    }

    fn write(&self, text: &str) {
        let path = NOTE.parse().unwrap();
        let version = self.files.info(&path).unwrap().unwrap().version;
        self.files
            .upload(&path, text.as_bytes(), Some(version))
            .unwrap();
    }

    fn publish(&self, text: &str) {
        let page = serde_json::json!({ "markdown": text }).to_string();
        self.files
            .publish_again(&self.link, page.as_bytes())
            .unwrap();
    }
}

fn until_here(owner: &Owner, text: &str, cx: &mut TestAppContext) {
    let vault = owner
        .window
        .vault(cx)
        .read_with(cx, |open, _| open.vault().clone());
    until("the change of the other computer", cx, |cx| {
        cx.executor().advance_clock(Duration::from_millis(100));
        vault.read(&vault_path(NOTE)).unwrap().text.as_ref() == text
    });
}

fn is_behind(links: &Entity<PublicLinks>, cx: &TestAppContext) -> bool {
    links.read_with(cx, |links, _| {
        links.is_behind(links.link(&vault_path(NOTE)).unwrap())
    })
}

#[gpui::test]
fn a_page_waits_for_the_computer_that_changed_the_note(cx: &mut TestAppContext) {
    let clock = Arc::new(TestClock::default());
    let server = TestServer::new(clock.clone());
    let owner = Owner::new(&server, cx);
    until("the note on the server", cx, |_| {
        server.files(&owner.vault).len() == 1
    });
    let (links, link) = published_by_ada(&owner, cx);
    let elsewhere = Elsewhere::new(&server, &owner, &links, cx);

    clock.advance(Duration::from_secs(60));
    elsewhere.write("An edit\n");
    until_here(&owner, "An edit\n", cx);
    for _ in 0..10 {
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_secs(1));
        std::thread::sleep(Duration::from_millis(10));
    }
    clock.advance(Duration::from_secs(10));
    elsewhere.publish("An edit\n");
    wait_long(cx);
    assert!(!is_behind(&links, cx));
    clock.advance(Duration::from_secs(60));
    write(&owner, "An edit here\n", cx);
    until("the page of the edit here", cx, |cx| {
        cx.executor().advance_clock(Duration::from_secs(1));
        opened(&server, &link).unwrap()["markdown"] == "An edit here\n"
    });

    clock.advance(Duration::from_secs(60));
    elsewhere.write("Private\n");
    until_here(&owner, "Private\n", cx);
    write(&owner, "Private, edited here\n", cx);
    until("the page that waits for a person", cx, |cx| {
        cx.executor().advance_clock(Duration::from_secs(1));
        is_behind(&links, cx)
    });
    wait_long(cx);
    let page = opened(&server, &link).unwrap().to_string();
    assert!(!page.contains("Private"), "{page}");
}

fn set_sync(owner: &Owner, links: &Entity<PublicLinks>, is_on: bool, cx: &mut TestAppContext) {
    owner.sync.update(cx, |sync, cx| sync.set_on(is_on, cx));
    until("sync to change", cx, |cx| {
        links.read_with(cx, |links, _| links.is_known()) == is_on
    });
}

/// Lets the app hear of a change, in less time than sync waits before it sends one.
fn wait_briefly(cx: &TestAppContext) {
    for _ in 0..20 {
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// The app can close before it sent the last change.
#[gpui::test]
fn a_page_follows_what_the_app_wrote_before_it_closed(cx: &mut TestAppContext) {
    let clock = Arc::new(TestClock::default());
    let server = TestServer::new(clock.clone());
    let owner = Owner::new(&server, cx);
    until("the note on the server", cx, |_| {
        server.files(&owner.vault).len() == 1
    });
    let (links, link) = published_by_ada(&owner, cx);
    let elsewhere = Elsewhere::new(&server, &owner, &links, cx);
    clock.advance(Duration::from_secs(60));
    write(&owner, "The last edit\n", cx);
    wait_briefly(cx);
    set_sync(&owner, &links, false, cx);
    assert_eq!(server.all_versions(&owner.vault).len(), 1);
    set_sync(&owner, &links, true, cx);
    clock.advance(Duration::from_secs(4));
    until("the page of the last edit", cx, |cx| {
        cx.executor().advance_clock(Duration::from_secs(1));
        opened(&server, &link).unwrap()["markdown"] == "The last edit\n"
    });
    assert!(!is_behind(&links, cx));

    clock.advance(Duration::from_secs(60));
    set_sync(&owner, &links, false, cx);
    elsewhere.write("Private\n");
    set_sync(&owner, &links, true, cx);
    until_here(&owner, "Private\n", cx);
    write(&owner, "Private, edited here\n", cx);
    until("the page that waits for a person", cx, |cx| {
        cx.executor().advance_clock(Duration::from_secs(1));
        is_behind(&links, cx)
    });
    set_sync(&owner, &links, false, cx);
    set_sync(&owner, &links, true, cx);
    wait_long(cx);
    let page = opened(&server, &link).unwrap().to_string();
    assert!(!page.contains("Private"), "{page}");
}

#[gpui::test]
fn a_page_waits_when_another_program_changed_the_note_meanwhile(cx: &mut TestAppContext) {
    let clock = Arc::new(TestClock::default());
    let server = TestServer::new(clock.clone());
    let owner = Owner::new(&server, cx);
    until("the note on the server", cx, |_| {
        server.files(&owner.vault).len() == 1
    });
    let (links, link) = published_by_ada(&owner, cx);
    clock.advance(Duration::from_secs(60));
    set_sync(&owner, &links, false, cx);
    std::fs::write(owner.window.folder.path().join(NOTE), "Private\n").unwrap();
    until_here(&owner, "Private\n", cx);
    write(&owner, "Private, edited here\n", cx);
    set_sync(&owner, &links, true, cx);
    until("the page that waits for a person", cx, |cx| {
        cx.executor().advance_clock(Duration::from_secs(1));
        is_behind(&links, cx)
    });
    wait_long(cx);
    let page = opened(&server, &link).unwrap().to_string();
    assert!(!page.contains("Private"), "{page}");
}

#[gpui::test]
fn a_page_that_missed_a_change_waits_for_a_person(cx: &mut TestAppContext) {
    let clock = Arc::new(TestClock::default());
    let server = TestServer::new(clock.clone());
    let owner = Owner::new(&server, cx);
    until("the note on the server", cx, |_| {
        server.files(&owner.vault).len() == 1
    });
    let files = owner.sync.read_with(cx, |sync, _| sync.files().unwrap());
    let path: SyncPath = NOTE.parse().unwrap();
    let link = files.publish(&path, br#"{"markdown":"The plan"}"#, None);
    let link = link.unwrap().link.unwrap();
    clock.advance(Duration::from_secs(60));
    write(&owner, "Private\n", cx);
    until("the upload", cx, |_| {
        server.all_versions(&owner.vault).len() == 2
    });

    let open = owner.window.vault(cx);
    let links = cx.update(|cx| PublicLinks::of(&open, cx));
    links.update(cx, PublicLinks::refresh);
    let known = |cx: &mut TestAppContext| {
        links.read_with(cx, |links, _| links.link(&vault_path(NOTE)).cloned())
    };
    until("the page that waits", cx, |cx| {
        cx.executor().advance_clock(Duration::from_secs(1));
        known(cx).is_some_and(|link| links.read_with(cx, |links, _| links.is_behind(&link)))
    });
    write(&owner, "Still private\n", cx);
    until("the next upload", cx, |_| {
        server.all_versions(&owner.vault).len() == 3
    });
    wait_long(cx);
    assert_eq!(
        opened(&server, link.expose()).unwrap()["markdown"],
        "The plan"
    );

    let waiting = known(cx).unwrap();
    let updated = links.update(cx, |links, cx| links.catch_up(&waiting, cx));
    cx.spawn(async move |_| updated.await.unwrap()).detach();
    until("the new page", cx, |_| {
        opened(&server, link.expose()).unwrap()["markdown"] == "Still private\n"
    });
    clock.advance(Duration::from_secs(60));
    write(&owner, "Public again\n", cx);
    until("the page that follows", cx, |cx| {
        cx.executor().advance_clock(Duration::from_secs(1));
        opened(&server, link.expose()).unwrap()["markdown"] == "Public again\n"
    });
}
