use std::sync::{Arc, Mutex};

use pretty_assertions::assert_eq;
use serde_json::json;
use sync::wire::{TemplateKind, TemplateShare};
use sync_client::{
    Error, OutgoingTemplate, Request, Response, TemplateReaders, TemplateSlug, Transport,
    TransportError, VaultFiles,
};
use sync_test_server::TestServer;

use crate::{
    setup::{Setup, connected, new_vault},
    sharing::{follow, invited, new_member},
};

const MEETING: OutgoingTemplate = OutgoingTemplate {
    kind: TemplateKind::Note,
    name: "Meeting",
    description: "Every week",
    readers: TemplateReaders::Team { group_id: None },
    includes_samples: false,
    content: b"the text of the template",
};

#[test]
fn the_team_gets_a_template_until_someone_stops_sharing_it() {
    let setup = Setup::new();
    let (owner, _) = setup.registered();
    let (vault, key) = new_vault(&owner);
    let member = new_member(&setup, "eve@example.org");
    follow(&member, &invited(&owner, &vault, &key, "eve@example.org"));
    let theirs = VaultFiles::new(member, vault.clone(), key.clone());
    let files = VaultFiles::new(owner.clone(), vault.clone(), key);

    let shared = files.share_template(&MEETING).unwrap();
    let listed = theirs.team_templates().unwrap();
    assert_eq!(listed, std::slice::from_ref(&shared));
    assert_eq!(listed[0].name, "Meeting");
    let content = theirs.template_content(&shared.id).unwrap();
    assert_eq!(content, MEETING.content);

    let update =
        |content| files.update_shared_template(&shared.id, TemplateKind::Note, None, content);
    let updated = update(b"newer").unwrap();
    assert!(updated.version > shared.version);
    assert_eq!(theirs.template_content(&shared.id).unwrap(), b"newer");
    let mixed_up = files.update_shared_template(&shared.id, TemplateKind::Database, None, b"rows");
    assert!(matches!(mixed_up, Err(Error::NotFound)));

    let board = owner.create_group(&vault, "Board", &[]).unwrap();
    let limited = OutgoingTemplate {
        readers: TemplateReaders::Team {
            group_id: Some(&board.id),
        },
        ..MEETING
    };
    let limited = files.change_shared_template(&shared.id, &limited).unwrap();
    assert_eq!(limited.group_name.as_deref(), Some("Board"));
    assert!(theirs.team_templates().unwrap().is_empty());
    assert!(matches!(update(b"for all"), Err(Error::NotFound)));

    files.stop_sharing_template(&shared.id).unwrap();
    setup.server.forget_requests();
    assert!(matches!(update(b"private"), Err(Error::NotFound)));
    assert!(files.team_templates().unwrap().is_empty());
    let sent = setup.server.requests();
    assert!(sent.iter().all(|request| request.body.is_empty()));

    let for_board = OutgoingTemplate {
        readers: TemplateReaders::Team {
            group_id: Some(&board.id),
        },
        ..MEETING
    };
    files.share_template(&for_board).unwrap();
    files.delete_group(&board.id).unwrap();
    assert!(files.overview().unwrap().groups.items.is_empty());
    assert!(theirs.team_templates().unwrap().is_empty());
}

#[test]
fn only_an_encrypted_template_is_from_the_team() {
    let setup = Setup::new();
    let (owner, _) = setup.registered();
    let (vault, key) = new_vault(&owner);
    let files = VaultFiles::new(owner, vault, key);
    let shared = files.share_template(&MEETING).unwrap();
    setup
        .server
        .replace_template(&shared.id, b"from the server");
    let content = files.template_content(&shared.id);
    assert!(matches!(content, Err(Error::Crypto(_))));
}

#[test]
fn a_published_template_is_open_until_it_is_for_the_team_again() {
    let setup = Setup::new();
    let (owner, _) = setup.registered();
    let (vault, key) = new_vault(&owner);
    let files = VaultFiles::new(owner.clone(), vault, key);
    let found = |shared: &TemplateShare| owner.public_template(&shared.slug.parse().unwrap());

    let shared = files.share_template(&MEETING).unwrap();
    assert!(matches!(found(&shared), Err(Error::NotFound)));
    let public = |readers| OutgoingTemplate { readers, ..MEETING };
    let change = |readers| files.change_shared_template(&shared.id, &public(readers));
    let linked = change(TemplateReaders::Link).unwrap();
    let (_, content) = found(&linked).unwrap();
    assert_eq!(content, MEETING.content);
    assert_eq!(files.team_templates().unwrap(), []);
    assert_eq!(owner.public_templates(None, "").unwrap(), []);
    change(TemplateReaders::Market).unwrap();
    assert_eq!(owner.public_templates(None, "").unwrap().len(), 1);

    change(MEETING.readers).unwrap();
    let encrypted = files.template_content(&shared.id).unwrap();
    assert_eq!(encrypted, MEETING.content);
    assert!(matches!(found(&shared), Err(Error::NotFound)));

    let long = vec![b' '; 1024 * 1024 + 1];
    let long = OutgoingTemplate {
        content: &long,
        ..public(TemplateReaders::Link)
    };
    assert!(matches!(files.share_template(&long), Err(Error::TooLarge)));
}

/// Keeps the names of the headers, and answers as the server.
struct Watched {
    server: TestServer,
    headers: Mutex<Vec<&'static str>>,
}

impl Transport for Watched {
    fn send(&self, request: Request) -> Result<Response, TransportError> {
        let names = request.headers.iter().map(|(name, _)| *name);
        self.headers.lock().unwrap().extend(names);
        self.server.send(request)
    }
}

#[test]
fn a_public_template_is_read_without_saying_who_asks() {
    let setup = Setup::new();
    let fields = json!({
        "kind": "note", "name": "Journal", "version": 2, "updated_at": "2026-12-26T10:00:00Z",
    });
    setup
        .server
        .publish_template("in-market", &fields, b"text", true);
    setup
        .server
        .publish_template("by-link", &fields, b"text", false);
    let huge = vec![b'x'; 5 * 1024 * 1024];
    setup.server.publish_template("huge", &fields, &huge, false);
    let transport = Arc::new(Watched {
        server: setup.server.clone(),
        headers: Mutex::default(),
    });
    let device = connected("https://sync.invalid", transport.clone(), setup.clock);

    let market = device
        .public_templates(Some(TemplateKind::Note), "jour")
        .unwrap();
    assert_eq!(market.len(), 1);
    assert_eq!(market[0].slug, "in-market");
    let databases = device
        .public_templates(Some(TemplateKind::Database), "")
        .unwrap();
    assert_eq!(databases, []);
    let (template, content) = device.public_template(&"by-link".parse().unwrap()).unwrap();
    assert_eq!((&*template.name, &*content), ("Journal", &b"text"[..]));
    assert_eq!(*transport.headers.lock().unwrap(), Vec::<&str>::new());
    setup.server.forget_requests();
    let refused = device.public_template(&"huge".parse().unwrap());
    assert!(matches!(refused, Err(Error::AnswerTooLong)), "{refused:?}");
    assert_eq!(setup.server.requests().len(), 1);

    for bad in ["../market", "a/b/c/d", "abc", "slug?x=1", ""] {
        assert!(bad.parse::<TemplateSlug>().is_err(), "{bad}");
    }
}
