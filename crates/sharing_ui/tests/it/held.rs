use std::{cell::Cell, rc::Rc, sync::Arc, time::Duration};

use gpui::{Entity, TestAppContext, px, size};
use pretty_assertions::assert_eq;
use sharing_ui::{Hold, MembersPage, PageEnded, PublicLinks};
use sync::{AccessLevel, Principal, Role, RuleEntry, SyncPath};
use sync_client::{SystemClock, VaultFiles};
use sync_test_server::TestServer;
use test_window::vault_path;

use crate::{
    MEMBER, NOTE, Owner,
    publish::{opened, wait_long, write},
    until,
};

/// The link of the note, which the member published.
fn published(
    member: &VaultFiles,
    owner: &Owner,
    is_member_known: bool,
    cx: &mut TestAppContext,
) -> (Entity<PublicLinks>, String) {
    let path: SyncPath = NOTE.parse().unwrap();
    until("the note on the server", cx, |_| {
        member.info(&path).unwrap().is_some()
    });
    let page = br#"{"markdown":"The plan"}"#;
    let link = member.publish(&path, page, None).unwrap().link.unwrap();
    if is_member_known {
        owner.sync.update(cx, |sync, cx| sync.refresh_sharing(cx));
    }
    let open = owner.window.vault(cx);
    let links = cx.update(|cx| PublicLinks::of(&open, cx));
    links.update(cx, PublicLinks::refresh);
    until("the link", cx, |cx| {
        links.read_with(cx, |links, _| links.link(&vault_path(NOTE)).is_some())
    });
    wait_long(cx);
    (links, link.expose().to_owned())
}

fn hold(links: &Entity<PublicLinks>, note: &str, cx: &TestAppContext) -> Option<Hold> {
    links.read_with(cx, |links, _| links.hold(links.link(&vault_path(note))?))
}

fn keep(links: &Entity<PublicLinks>, note: &str, cx: &mut TestAppContext) {
    links.update(cx, |links, cx| {
        let link = links.link(&vault_path(note)).unwrap().clone();
        links.keep(&link, cx);
    });
}

/// Has the app forget everything that it does not keep in the vault.
fn sync_again(owner: &Owner, links: &Entity<PublicLinks>, cx: &mut TestAppContext) {
    for is_on in [false, true] {
        owner.sync.update(cx, |sync, cx| sync.set_on(is_on, cx));
        until("sync to change", cx, |cx| {
            links.read_with(cx, |links, _| links.is_known()) == is_on
        });
    }
    wait_long(cx);
}

fn text(server: &TestServer, link: &str) -> String {
    let page = opened(server, link).unwrap();
    page["markdown"].as_str().unwrap().to_owned()
}

/// The page of the member's note once the owner removed the member with one of the answers.
fn removed(
    server: &TestServer,
    answer: &str,
    cx: &mut TestAppContext,
) -> (Owner, Entity<PublicLinks>, String) {
    let owner = Owner::new(server, cx);
    let member = owner.member(server, cx);
    let (links, link) = published(&member, &owner, true, cx);
    let open = owner.window.vault(cx);
    let config = open.read_with(cx, |open, _| open.config().clone());
    cx.update(|cx| cx.reset_prompt_builder());
    let (page, page_cx) = cx.add_window_view(|window, cx| MembersPage::new(&config, window, cx));
    page_cx.simulate_resize(size(px(760.), px(2400.)));
    page.update_in(page_cx, |page, window, cx| {
        let member = owner.sync.read_with(cx, |sync, _| {
            let mut members = sync.members().iter();
            members
                .find(|member| member.email == MEMBER)
                .unwrap()
                .clone()
        });
        page.remove(&member, false, window, cx);
    });
    page_cx.simulate_prompt_answer(answer);
    (owner, links, link)
}

#[gpui::test]
fn the_page_of_a_removed_member_can_end_with_them(cx: &mut TestAppContext) {
    let server = TestServer::new(Arc::new(SystemClock));
    let (_owner, _links, link) = removed(&server, "Remove and Stop Publishing", cx);
    until("the stop", cx, |_| opened(&server, &link).is_none());
}

#[gpui::test]
fn the_page_of_a_removed_member_ends_when_the_settings_close_meanwhile(cx: &mut TestAppContext) {
    let server = TestServer::new(Arc::new(SystemClock));
    let (owner, _links, link) = removed(&server, "Remove and Stop Publishing", cx);
    let files = owner.sync.read_with(cx, |sync, _| sync.files().unwrap());
    while files.overview().unwrap().members.items.len() > 1 {
        assert!(cx.executor().tick());
    }
    assert!(opened(&server, &link).is_some());

    let page = cx.windows().into_iter();
    let page = page.filter_map(|window| window.downcast::<MembersPage>());
    for page in page {
        page.update(cx, |_, window, _| window.remove_window())
            .unwrap();
    }

    until("the stop", cx, |_| opened(&server, &link).is_none());
}

#[gpui::test]
fn the_page_of_a_removed_member_waits_for_a_person(cx: &mut TestAppContext) {
    let server = TestServer::new(Arc::new(SystemClock));
    let (owner, links, link) = removed(&server, "Remove", cx);
    until("the question", cx, |cx| {
        hold(&links, NOTE, cx) == Some(Hold::AuthorLeft)
    });

    write(&owner, "Later\n", cx);
    wait_long(cx);
    assert_eq!(text(&server, &link), "The plan");
    keep(&links, NOTE, cx);
    until("the page that follows", cx, |cx| {
        cx.executor().advance_clock(Duration::from_secs(1));
        text(&server, &link) == "Later\n"
    });
    sync_again(&owner, &links, cx);
    assert_eq!(hold(&links, NOTE, cx), None);
}

#[gpui::test]
fn a_public_note_in_a_closed_folder_waits_and_ends_when_it_leaves(cx: &mut TestAppContext) {
    const CLOSED: &str = "Closed/Plan.md";
    let server = TestServer::new(Arc::new(SystemClock));
    let owner = Owner::new(&server, cx);
    let member = owner.member(&server, cx);
    let (links, link) = published(&member, &owner, true, cx);
    close(&owner, "Closed/", &[], cx);
    let open = owner.window.vault(cx);
    let vault = open.read_with(cx, |open, _| open.vault().clone());
    vault
        .create(&vault_path("Secret/Other.md"), b"Other\n")
        .unwrap();

    vault
        .rename(&vault_path(NOTE), &vault_path(CLOSED))
        .unwrap();
    until("the question", cx, |cx| {
        cx.executor().advance_clock(Duration::from_secs(1));
        hold(&links, CLOSED, cx) == Some(Hold::Limited)
    });
    let base = vault.read(&vault_path(CLOSED)).unwrap().revision;
    vault.edit(&vault_path(CLOSED), base, "Private\n").unwrap();
    wait_long(cx);
    sync_again(&owner, &links, cx);
    assert_eq!(hold(&links, CLOSED, cx), Some(Hold::Limited));
    assert_eq!(text(&server, &link), "The plan");
    assert!(owner.window.shows("toast", cx));
    keep(&links, CLOSED, cx);
    cx.run_until_parked();
    assert!(!owner.window.shows("toast", cx));
    sync_again(&owner, &links, cx);
    assert_eq!(hold(&links, CLOSED, cx), None);

    let ended = Rc::new(Cell::new(false));
    let seen = ended.clone();
    let _ended = cx.update(|cx| {
        cx.subscribe(&links, move |_, ended, _| {
            seen.set(matches!(ended, PageEnded::Moved(note) if note.as_str() == NOTE));
        })
    });
    vault
        .rename(&vault_path(CLOSED), &vault_path(NOTE))
        .unwrap();
    until("the end of the page", cx, |cx| {
        cx.executor().advance_clock(Duration::from_secs(1));
        ended.get()
    });
    assert_eq!(opened(&server, &link), None);
}

/// Lets only these people and the owner open the folder.
fn close(owner: &Owner, folder: &str, readers: &[RuleEntry], cx: &mut TestAppContext) {
    let files = owner.sync.read_with(cx, |sync, _| sync.files().unwrap());
    let closed = |rule: &mut sync::PathRule| {
        rule.restricted = true;
        rule.entries = readers.to_vec();
    };
    files
        .client()
        .change_path_rule(&owner.vault, folder, closed)
        .unwrap();
    owner.sync.update(cx, |sync, cx| sync.refresh_sharing(cx));
    cx.run_until_parked();
}

#[gpui::test]
fn a_closed_folder_with_another_name_asks_nothing(cx: &mut TestAppContext) {
    const RENAMED: &str = "Hidden/Plan.md";
    let server = TestServer::new(Arc::new(SystemClock));
    let owner = Owner::new(&server, cx);
    let member = owner.member(&server, cx);
    let (links, link) = published(&member, &owner, true, cx);
    let user_id = owner.sync.read_with(cx, |sync, _| {
        let mut members = sync.members().iter();
        members
            .find(|member| member.role == Role::Editor)
            .unwrap()
            .user_id
            .clone()
    });
    let reader = RuleEntry {
        principal: Principal::User(user_id),
        level: AccessLevel::Edit,
    };
    close(&owner, "Secret/", &[reader], cx);
    until("the question", cx, |cx| {
        hold(&links, NOTE, cx) == Some(Hold::Limited)
    });
    keep(&links, NOTE, cx);

    let open = owner.window.vault(cx);
    let vault = open.read_with(cx, |open, _| open.vault().clone());
    vault
        .rename(&vault_path("Secret"), &vault_path("Hidden"))
        .unwrap();
    until("the link at its new place", cx, |cx| {
        cx.executor().advance_clock(Duration::from_secs(1));
        assert_eq!(hold(&links, RENAMED, cx), None);
        links.read_with(cx, |links, _| links.link(&vault_path(RENAMED)).is_some())
    });
    owner.sync.update(cx, |sync, cx| sync.refresh_sharing(cx));
    wait_long(cx);
    assert!(
        server
            .path_rules(&owner.vault)
            .iter()
            .any(|rule| rule.path == "Hidden/" && rule.restricted)
    );
    assert_eq!(hold(&links, RENAMED, cx), None);
    sync_again(&owner, &links, cx);
    assert_eq!(hold(&links, RENAMED, cx), None);
    assert!(opened(&server, &link).is_some());

    close(&owner, "Hidden/Inner/", &[], cx);
    vault
        .rename(&vault_path(RENAMED), &vault_path("Hidden/Inner/Plan.md"))
        .unwrap();
    until("the question of the inner folder", cx, |cx| {
        cx.executor().advance_clock(Duration::from_secs(1));
        hold(&links, "Hidden/Inner/Plan.md", cx) == Some(Hold::Limited)
    });
}

#[gpui::test]
fn a_page_that_ended_while_the_vault_was_away_is_told(cx: &mut TestAppContext) {
    let server = TestServer::new(Arc::new(SystemClock));
    let owner = Owner::new(&server, cx);
    let member = owner.member(&server, cx);
    let (links, link) = published(&member, &owner, true, cx);
    close(&owner, "Secret/", &[], cx);
    until("the question", cx, |cx| {
        hold(&links, NOTE, cx) == Some(Hold::Limited)
    });
    keep(&links, NOTE, cx);
    wait_long(cx);

    let told = Rc::new(Cell::new(0));
    let seen = told.clone();
    let _ended = cx.update(|cx| {
        cx.subscribe(&links, move |_, ended, _| {
            assert!(matches!(ended, PageEnded::Away(note) if note.as_str() == NOTE));
            seen.set(seen.get() + 1);
        })
    });
    sync_again(&owner, &links, cx);
    assert_eq!(told.get(), 0);

    let files = owner.sync.read_with(cx, |sync, _| sync.files().unwrap());
    owner.sync.update(cx, |sync, cx| sync.set_on(false, cx));
    until("sync to stop", cx, |cx| {
        links.read_with(cx, |links, _| !links.is_known())
    });
    files.delete(&NOTE.parse().unwrap(), None).unwrap();
    assert_eq!(opened(&server, &link), None);
    owner.sync.update(cx, |sync, cx| sync.set_on(true, cx));
    until("the note that left", cx, |cx| {
        cx.executor().advance_clock(Duration::from_secs(1));
        told.get() == 1
    });
    sync_again(&owner, &links, cx);
    assert_eq!(told.get(), 1);
}
