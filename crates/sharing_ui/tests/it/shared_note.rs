use std::{io::Cursor, sync::Arc};

use base64ct::{Base64, Encoding};
use gpui::TestAppContext;
use image::{ImageFormat, RgbaImage};
use pretty_assertions::assert_eq;
use sync::SyncPath;
use sync_client::SystemClock;
use sync_test_server::TestServer;
use workspace::open_app_link;

use crate::{NOTE, Owner, until};

fn picture() -> String {
    let mut bytes = Cursor::new(Vec::new());
    let pixels = RgbaImage::new(2, 1);
    pixels.write_to(&mut bytes, ImageFormat::Png).unwrap();
    Base64::encode_string(bytes.get_ref())
}

#[gpui::test]
fn the_public_note_of_someone_else_becomes_a_copy_only_when_asked(cx: &mut TestAppContext) {
    let server = TestServer::new(Arc::new(SystemClock));
    let owner = Owner::new(&server, cx);
    let files = owner.sync.read_with(cx, |sync, _| sync.files().unwrap());
    let path: SyncPath = NOTE.parse().unwrap();
    let svg = Base64::encode_string(b"<svg><image href=\"/etc/hosts\"/></svg>");
    let page = serde_json::json!({
        "v": 1,
        "title": "../a: [plan]\n",
        "author": "Ada",
        "tags": ["trip", "sun"],
        "markdown": "![sun](picture-1) ![[pic/2.png|80]] ![x](picture-3) ![y](gone.png) `![](picture-1)` #sun $x^2$",
        "attachments": [
            {"path": "picture-1", "type": "image/png", "data": picture()},
            {"path": "pic/2.png", "type": "image/png", "data": picture()},
            {"path": "picture-3", "type": "image/svg+xml", "data": svg},
        ],
    });
    let link = files.publish(&path, page.to_string().as_bytes(), None);
    let link = link.unwrap().link.unwrap().expose().to_owned();
    let (page, key) = link.split_once('#').unwrap();
    let (server_url, id) = page.split_once("/s/").unwrap();

    let app_link = format!("pitaya://s/{id}?server={server_url}#{key}");
    cx.update(|cx| open_app_link(&app_link, cx));
    cx.run_until_parked();
    let window = &owner.window;
    assert!(window.shows("public-note.go-on", cx));
    assert!(!window.shows("public-note.text", cx));
    window.click("public-note.go-on", cx);
    until("the note", cx, |cx| window.shows("public-note.text", cx));
    until("the formula", cx, |cx| window.shows("formula", cx));
    let name = "a plan";
    let note = format!("{name}.md");
    assert_eq!(window.on_disk(&note), None);

    window.click("public-note.go-on", cx);
    until("the copy", cx, |_| window.on_disk(&note).is_some());
    let first = format!("./{}%201.png", name.replace(' ', "%20"));
    assert_eq!(
        window.on_disk(&note).unwrap(),
        format!(
            "---\ntags:\n  - trip\n---\n![sun]({first}) ![[{name} 2.png|80]] ![x](picture-3) ![y](gone.png) `![](picture-1)` #sun $x^2$"
        )
    );
    assert!(window.folder.path().join(format!("{name} 1.png")).exists());

    cx.update(|cx| open_app_link(&app_link, cx));
    cx.run_until_parked();
    window.keys("enter", cx);
    until("the note again", cx, |cx| {
        window.shows("public-note.text", cx)
    });
    window.click("public-note.go-on", cx);
    let second = format!("{name} 2.md");
    until("the second copy", cx, |_| window.on_disk(&second).is_some());
    let picture = format!("./{}%202%201.png", name.replace(' ', "%20"));
    assert!(window.on_disk(&second).unwrap().contains(&picture));
}
