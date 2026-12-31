use std::io::Read;

use flate2::read::GzDecoder;
use pretty_assertions::assert_eq;
use sync::{ShareKey, SyncPath};
use sync_client::{Error, PublicLink, SettingsChange};

use crate::setup::{Setup, new_files};

/// What someone sees who has nothing but the link.
fn opened(setup: &Setup, link: &PublicLink) -> Option<String> {
    let (url, key) = link.link.as_ref().unwrap().expose().split_once("#k=")?;
    let page = setup.server.page(url)?;
    let page = ShareKey::from_base64url(key).unwrap().open(&page).unwrap();
    let mut text = String::new();
    GzDecoder::new(&*page).read_to_string(&mut text).unwrap();
    Some(text)
}

#[test]
fn a_public_link_opens_the_page_and_the_server_never_sees_its_key() {
    let setup = Setup::new();
    let (device, _) = setup.registered();
    let files = new_files(&device);
    let note: SyncPath = "Trip.md".parse().unwrap();
    assert!(matches!(
        files.publish(&note, b"first", None),
        Err(Error::NotFound)
    ));

    files.upload(&note, b"text", None).unwrap();
    let link = files.publish(&note, b"first", None).unwrap();
    assert_eq!(opened(&setup, &link).as_deref(), Some("first"));
    let known = files.public_links().unwrap().links.remove(0);
    let shown = link.link.as_ref().unwrap();
    assert_eq!(known.link.as_ref(), Some(shown));
    let (_, key) = shown.expose().split_once("#k=").unwrap();
    assert!(!setup.server.has_seen(key));

    files.publish_again(&known, b"second").unwrap();
    assert_eq!(opened(&setup, &link).as_deref(), Some("second"));
    assert_eq!(files.published_page(&known).unwrap(), b"second");
    let moved: SyncPath = "Journey.md".parse().unwrap();
    files.rename(&note, &moved, None).unwrap();
    assert_eq!(files.public_links().unwrap().links[0].path, "Journey.md");
    files.upload(&note, b"private", None).unwrap();
    let mixed_up = files.publish_again(&known, b"private");
    assert!(matches!(mixed_up, Err(Error::NotFound)));
    assert_eq!(opened(&setup, &link).as_deref(), Some("second"));

    files.stop_publishing(&link.id).unwrap();
    assert_eq!(opened(&setup, &link), None);
    let late = files.publish_again(&known, b"third");
    assert!(matches!(late, Err(Error::NotFound)));
    assert!(files.public_links().unwrap().links.is_empty());
}

#[test]
fn a_link_of_a_later_version_is_not_taken_for_none() {
    let setup = Setup::new();
    let (device, _) = setup.registered();
    let files = new_files(&device);
    let note: SyncPath = "Trip.md".parse().unwrap();
    files.upload(&note, b"text", None).unwrap();
    let link = files.publish(&note, b"page", None).unwrap();
    setup.server.set_share_key(&link.id, "?");
    let links = files.public_links().unwrap();
    assert_eq!(links.unreadable, ["Trip.md"]);
}

#[test]
fn a_page_that_the_server_refuses_leaves_no_link() {
    let setup = Setup::new();
    let (device, _) = setup.registered();
    let files = new_files(&device);
    let note: SyncPath = "Trip.md".parse().unwrap();
    files.upload(&note, b"text", None).unwrap();
    let change = SettingsChange {
        allow_public_links: Some(false),
        ..SettingsChange::default()
    };
    device.change_vault(files.vault(), &change).unwrap();
    assert!(matches!(
        files.publish(&note, b"page", None),
        Err(Error::NoAccess(_))
    ));
    assert!(files.public_links().unwrap().links.is_empty());
}
