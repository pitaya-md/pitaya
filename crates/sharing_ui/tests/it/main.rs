#![allow(
    clippy::unwrap_used,
    reason = "helpers outside #[test] functions unwrap too"
)]

mod held;
mod publish;
mod shared_note;
mod team;

use std::{
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use gpui::{
    AnyWindowHandle, App, Entity, Modifiers, TestAppContext, VisualTestContext, point, px, size,
};
use plugin_ui::SecretKeeper;
use pretty_assertions::assert_eq;
use properties::Actor;
use property_ui::VaultProperties;
use secrets::{MemorySecrets, Password, Secret, SecretStore};
use settings_ui::{SettingsWindow, open_settings};
use sharing_ui::{AccessView, MembersPage};
use sync::{
    AccessLevel, IdentityKey, PathRule, Principal, Role, RuleEntry, SyncPath, VaultId,
    missing_comment_rules, wire::EncryptionMode,
};
use sync_client::{
    Client, ClientOptions, DeviceInfo, InviteLink, NewInvite, SystemClock, VaultFiles,
    VaultKeyAccess,
};
use sync_engine::Phase;
use sync_test_server::TestServer;
use sync_ui::{RemoteChoice, SyncServices, VaultSync};
use test_window::{TestWindow, vault_path};
use workspace::{AppStore, SAVE_DELAY};

const OWNER: &str = "ada@example.org";
const MEMBER: &str = "eve@example.org";
const GUEST: &str = "bob@example.org";
const PASSWORD: &str = "correct horse battery";
const NOTE: &str = "Secret/Plan.md";
const COMMENTS: &str = ".pitaya/comments/Secret/Plan.md.json";

fn client(server: &TestServer, secrets: Arc<dyn SecretStore>) -> Client {
    Client::new(ClientOptions {
        server: "https://sync.invalid".parse().unwrap(),
        device: DeviceInfo {
            name: "Computer".to_owned(),
            kind: "macos".to_owned(),
        },
        transport: Arc::new(server.clone()),
        secrets,
        clock: Arc::new(SystemClock),
    })
}

fn registered(server: &TestServer, email: &str, secrets: Arc<dyn SecretStore>) -> Client {
    let client = client(server, secrets);
    let password = Password::new(PASSWORD.to_owned());
    client.register(email, &password, "").unwrap();
    client
}

fn until(
    what: &str,
    cx: &mut TestAppContext,
    mut is_done: impl FnMut(&mut TestAppContext) -> bool,
) {
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        cx.run_until_parked();
        if is_done(cx) {
            return;
        }
        assert!(Instant::now() < end, "waited too long for {what}");
        thread::sleep(Duration::from_millis(30));
    }
}

/// The app of the owner, on a vault that syncs.
struct Owner {
    window: TestWindow,
    sync: Entity<VaultSync>,
    vault: VaultId,
}

impl Owner {
    fn new(server: &TestServer, cx: &mut TestAppContext) -> Self {
        Self::local(server, &[(NOTE, "The plan\n")], cx).link(cx)
    }

    /// The app of someone who is signed in, on a vault that does not sync.
    fn local(server: &TestServer, files: &[(&str, &str)], cx: &mut TestAppContext) -> Local {
        let secrets = Arc::new(MemorySecrets::default());
        let there = registered(server, OWNER, secrets.clone());
        Self::with_secrets(server, files, secrets, there, cx)
    }

    fn with_secrets(
        server: &TestServer,
        files: &[(&str, &str)],
        secrets: Arc<dyn SecretStore>,
        there: Client,
        cx: &mut TestAppContext,
    ) -> Local {
        let services = SyncServices {
            official: Some("https://sync.invalid".parse().unwrap()),
            plans: None,
            device: DeviceInfo {
                name: "Computer".to_owned(),
                kind: "macos".to_owned(),
            },
            transport: Arc::new(server.clone()),
            secrets,
            clock: Arc::new(SystemClock),
        };
        let init = |cx: &mut App| {
            cx.set_global(SecretKeeper(services.secrets.clone()));
            cx.set_global(services);
            live_index::init(cx);
            history_ui::init(cx).unwrap();
            templates_ui::init(cx).unwrap();
            database_ui::init(cx).unwrap();
            sync_ui::init(cx).unwrap();
            sharing_ui::init(cx).unwrap();
        };
        let window = TestWindow::new(files, init, cx);
        let config = window
            .vault(cx)
            .read_with(cx, |vault, _| vault.config().clone());
        let sync = cx.read(|cx| VaultSync::of_config(&config, cx).unwrap());
        until("the sync settings", cx, |cx| {
            sync.read_with(cx, |sync, _| sync.link().is_some())
        });
        Local {
            window,
            sync,
            there,
        }
    }
}

struct Local {
    window: TestWindow,
    sync: Entity<VaultSync>,
    there: Client,
}

impl Local {
    fn link(self, cx: &mut TestAppContext) -> Owner {
        let Self {
            window,
            sync,
            there,
        } = self;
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
        let vault = there.vaults().unwrap().remove(0).id;
        Owner {
            window,
            sync,
            vault,
        }
    }
}

impl Owner {
    /// Another computer, of an editor who shares the vault.
    fn member(&self, server: &TestServer, cx: &TestAppContext) -> VaultFiles {
        let member = registered(server, MEMBER, Arc::new(MemorySecrets::default()));
        let files = self.sync.read_with(cx, |sync, _| sync.files().unwrap());
        let invite = NewInvite {
            id: "invite".to_owned(),
            email: MEMBER.to_owned(),
            role: Role::Editor,
            grants: Vec::new(),
        };
        let VaultKeyAccess::Open(key) = files.client().vault_key(&self.vault).unwrap() else {
            panic!("the owner has no key");
        };
        let invite = files.client().invite(&self.vault, &key, &invite).unwrap();
        accept(&member, invite.link.as_ref().unwrap());
        VaultFiles::new(member, self.vault.clone(), key)
    }
}

fn press(name: &'static str, cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, _| window.refresh());
    let place = cx.debug_bounds(name).unwrap().center();
    cx.simulate_click(place, Modifiers::none());
    cx.run_until_parked();
}

/// Presses somewhere on a control with several parts.
fn press_at(name: &'static str, part: f32, cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, _| window.refresh());
    let place = cx.debug_bounds(name).unwrap();
    let place = point(place.left() + place.size.width * part, place.center().y);
    cx.simulate_click(place, Modifiers::none());
    cx.run_until_parked();
}

/// The link that a button copies, once the button is there.
fn copied(name: &'static str, cx: &mut VisualTestContext) -> Secret {
    until(name, cx, |cx| {
        let mut cx = VisualTestContext::from_window(settings(cx), cx);
        cx.update(|window, _| window.refresh());
        cx.debug_bounds(name).is_some()
    });
    press(name, cx);
    Secret::new(cx.read_from_clipboard().unwrap().text().unwrap())
}

fn settings(cx: &TestAppContext) -> AnyWindowHandle {
    let mut windows = cx.windows().into_iter();
    let settings = windows.find(|window| window.downcast::<SettingsWindow>().is_some());
    settings.unwrap()
}

fn accept(member: &Client, link: &Secret) {
    let link: InviteLink = link.expose().parse().unwrap();
    member.accept_invite_link(&link.secrets).unwrap();
}

fn level(member: &Client, vault: &VaultId, path: &str) -> AccessLevel {
    let path: SyncPath = path.parse().unwrap();
    member.overview(vault).unwrap().access.level(&path)
}

#[gpui::test]
fn an_owner_invites_someone_and_closes_a_folder(cx: &mut TestAppContext) {
    let server = TestServer::new(Arc::new(SystemClock));
    let owner = Owner::new(&server, cx);
    let member = registered(&server, MEMBER, Arc::new(MemorySecrets::default()));
    let guest = registered(&server, GUEST, Arc::new(MemorySecrets::default()));
    let sync = owner.sync.clone();

    cx.update(|cx| open_settings(Some("members"), cx));
    cx.run_until_parked();
    let mut settings = VisualTestContext::from_window(settings(cx), cx);
    settings.simulate_resize(size(px(1000.), px(1400.)));
    let settings_cx = &mut settings;
    press("members.invite", settings_cx);
    settings_cx.simulate_input("eve@example.org, ada@example.org");
    press("invite.send", settings_cx);
    let link = copied("invite.copy-eve@example.org", settings_cx);
    press("invite.done", settings_cx);
    accept(&member, &link);
    assert!(matches!(
        member.vault_key(&owner.vault).unwrap(),
        VaultKeyAccess::Open(_)
    ));
    assert_eq!(level(&member, &owner.vault, NOTE), AccessLevel::Edit);

    press("members.invite", settings_cx);
    settings_cx.simulate_input(GUEST);
    press_at("invite.kind", 0.75, settings_cx);
    press("invite.place", settings_cx);
    settings_cx.simulate_input("plan");
    press("invite.place-Secret/Plan.md", settings_cx);
    press("invite.send", settings_cx);
    let link = copied("invite.copy-bob@example.org", settings_cx);
    press("invite.done", settings_cx);
    accept(&guest, &link);
    for open in [NOTE, COMMENTS] {
        assert_eq!(level(&guest, &owner.vault, open), AccessLevel::Edit);
    }
    assert_eq!(level(&guest, &owner.vault, "Other.md"), AccessLevel::None);

    let (access, access_cx) = cx.add_window_view(|window, cx| {
        AccessView::new(&sync, &vault_path("Secret"), true, window, cx)
    });
    access.update(access_cx, |access, cx| access.restrict(true, cx));
    until("the closed folder", access_cx, |_| {
        level(&member, &owner.vault, NOTE) == AccessLevel::None
    });
    assert_eq!(level(&member, &owner.vault, COMMENTS), AccessLevel::None);

    until("the member", access_cx, |cx| {
        sync.read_with(cx, |sync, _| sync.members().len() == 3)
    });
    let eve = sync.read_with(access_cx, |sync, _| {
        let mut members = sync.members().iter();
        let eve = members.find(|member| member.email == MEMBER).unwrap();
        Principal::User(eve.user_id.clone())
    });
    until("the opened folder", access_cx, |cx| {
        access.update(cx, |access, cx| {
            access.set(&eve, Some(AccessLevel::View), cx);
        });
        cx.run_until_parked();
        level(&member, &owner.vault, NOTE) == AccessLevel::View
    });
    assert_eq!(level(&member, &owner.vault, COMMENTS), AccessLevel::View);
    let rules = sync.read_with(access_cx, |sync, _| {
        missing_comment_rules(&sync.overview().unwrap().rules)
    });
    assert_eq!(rules, []);
}

#[gpui::test]
fn a_guest_gets_several_places_with_one_invitation(cx: &mut TestAppContext) {
    let server = TestServer::new(Arc::new(SystemClock));
    let files = [NOTE, "Work/Trip.md", "Work/Costs.md", "Home/Trip.md"].map(|path| (path, "Text"));
    let owner = Owner::local(&server, &files, cx).link(cx);
    let guest = registered(&server, MEMBER, Arc::new(MemorySecrets::default()));
    let sync = owner.sync.clone();
    let (access, access_cx) = cx
        .add_window_view(|window, cx| AccessView::new(&sync, &vault_path(NOTE), false, window, cx));
    access_cx.simulate_resize(size(px(760.), px(2400.)));
    access_cx.update(|window, _| window.activate_window());
    press("access.guest", access_cx);
    access_cx.simulate_input(MEMBER);
    press("access.place", access_cx);
    access_cx.simulate_input("costs");
    press("access.add-Work/Costs.md", access_cx);
    press("access.place", access_cx);
    access_cx.simulate_input("trip");
    press("access.add-Home/Trip.md", access_cx);
    press("access.invite", access_cx);
    until("the invitation", access_cx, |cx| {
        access.read_with(cx, |access, _| access.invite_link().is_some())
    });
    let link = access.read_with(access_cx, |access, _| access.invite_link().unwrap().clone());
    accept(&guest, &link);
    let levels = |path| level(&guest, &owner.vault, path);
    for open in [NOTE, COMMENTS, "Work/Costs.md", "Home/Trip.md"] {
        assert_eq!(levels(open), AccessLevel::View, "{open}");
    }
    for closed in ["Work/Trip.md", ".pitaya/comments/Work/Trip.md.json"] {
        assert_eq!(levels(closed), AccessLevel::None, "{closed}");
    }
}

#[gpui::test]
fn someone_in_the_vault_never_loses_access_to_the_places_they_get(cx: &mut TestAppContext) {
    const EDITED: &str = "Closed/Edited.md";
    const UNCLEAR: &str = "Closed/Caf\u{e9}.md";
    const LAST: &str = "Closed/Last.md";
    let server = TestServer::new(Arc::new(SystemClock));
    let files = [NOTE, "Open.md", EDITED, UNCLEAR, LAST].map(|path| (path, "Text"));
    let owner = Owner::local(&server, &files, cx).link(cx);
    let member = owner.member(&server, cx);
    let files = owner.sync.read_with(cx, |sync, _| sync.files().unwrap());
    owner
        .sync
        .update(cx, |sync, cx| sync.change_sharing(|_| Ok(()), cx))
        .detach();
    let find = |cx: &TestAppContext| {
        owner.sync.read_with(cx, |sync, _| {
            let mut members = sync.members().iter();
            let member = members.find(|known| known.email == MEMBER)?;
            Some(member.user_id.clone())
        })
    };
    until("the member", cx, |cx| find(cx).is_some());
    let user = find(cx).unwrap();
    let put = |path: &str, entries: &[AccessLevel]| {
        let entries = entries.iter().map(|level| RuleEntry {
            principal: Principal::User(user.clone()),
            level: *level,
        });
        let rule = PathRule {
            path: path.to_owned(),
            restricted: true,
            entries: entries.collect(),
        };
        files.client().put_rule(&owner.vault, &rule).unwrap();
    };
    put("Closed/", &[]);
    put(EDITED, &[AccessLevel::Edit]);
    put("Closed/Cafe\u{301}.md", &[]);

    let sync = owner.sync.clone();
    let (access, access_cx) = cx
        .add_window_view(|window, cx| AccessView::new(&sync, &vault_path(NOTE), false, window, cx));
    access_cx.simulate_resize(size(px(760.), px(2400.)));
    access_cx.update(|window, _| window.activate_window());
    press("access.guest", access_cx);
    access_cx.simulate_input(MEMBER);
    let places = [
        ("open", "access.add-Open.md"),
        ("edited", "access.add-Closed/Edited.md"),
        ("caf", "access.add-Closed/Caf\u{e9}.md"),
        ("last", "access.add-Closed/Last.md"),
    ];
    for (query, add) in places {
        press("access.place", access_cx);
        access_cx.simulate_input(query);
        press(add, access_cx);
    }
    press("access.invite", access_cx);
    until("the place that does not open", access_cx, |cx| {
        access.read_with(cx, |access, cx| access.problem(cx).is_some())
    });
    access_cx.update(|window, _| window.refresh());
    access_cx.run_until_parked();
    let levels = |path| level(member.client(), &owner.vault, path);
    assert_eq!(levels(LAST), AccessLevel::None);
    for (name, is_left) in [
        ("access.remove-Open.md", false),
        ("access.remove-Closed/Edited.md", false),
        ("access.remove-Closed/Caf\u{e9}.md", true),
        ("access.remove-Closed/Last.md", true),
    ] {
        assert_eq!(access_cx.debug_bounds(name).is_some(), is_left, "{name}");
    }

    let unclear = PathRule::none("Closed/Cafe\u{301}.md");
    files.client().put_rule(&owner.vault, &unclear).unwrap();
    press("access.invite", access_cx);
    until("the other places", access_cx, |_| {
        levels(LAST) == AccessLevel::View
    });
    for path in [NOTE, COMMENTS, "Open.md", EDITED] {
        assert_eq!(levels(path), AccessLevel::Edit, "{path}");
    }
    assert_eq!(levels(UNCLEAR), AccessLevel::View);
    let rules = server.path_rules(&owner.vault);
    let is_open = |path: &str| {
        rules
            .iter()
            .any(|rule| rule.path == path && !rule.restricted)
    };
    assert!([NOTE, "Open.md"].into_iter().all(is_open));
}

#[gpui::test]
fn a_person_reads_the_key_of_their_own_device(cx: &mut TestAppContext) {
    let server = TestServer::new(Arc::new(SystemClock));
    let owner = Owner::new(&server, cx);
    let config = owner
        .window
        .vault(cx)
        .read_with(cx, |vault, _| vault.config().clone());
    let (page, page_cx) = cx.add_window_view(|window, cx| MembersPage::new(&config, window, cx));
    until("the own key", page_cx, |cx| {
        page.read_with(cx, |page, cx| page.own_key(cx).is_some())
    });
    let own = page.read_with(page_cx, |page, cx| page.own_key(cx));
    assert_eq!(page.read_with(page_cx, |page, cx| page.false_key(cx)), None);

    let other = *IdentityKey::generate().unwrap().public_key();
    server.replace_public_key(OWNER, &other.to_string());
    let read_again = owner
        .sync
        .update(page_cx, |sync, cx| sync.change_sharing(|_| Ok(()), cx));
    page_cx
        .spawn(async move |_| read_again.await.unwrap())
        .detach();
    until("the other key", page_cx, |cx| {
        page.read_with(cx, |page, cx| page.false_key(cx)) == Some(other.fingerprint())
    });
    assert_eq!(page.read_with(page_cx, |page, cx| page.own_key(cx)), own);

    owner.sync.update(page_cx, |sync, cx| sync.unlink(cx));
    until("the vault without sync", page_cx, |cx| {
        owner.sync.read_with(cx, |sync, _| sync.files().is_none())
    });
    assert_eq!(page.read_with(page_cx, |page, cx| page.own_key(cx)), own);
}

const EDITED: &[(&str, &str)] = &[
    (
        ".pitaya/schema/properties.json",
        r#"{"version":1,"properties":[{
            "id":"00000000-0000-4000-8000-000000000001","key":"editor","name":"Editor",
            "type":"last_edited_by","createdAt":"2026-01-01T00:00:00Z"
        }]}"#,
    ),
    ("Note.md", "---\neditor: them\n---\n"),
];

/// Types into the open note, and reads who edited it.
fn editor_after_typing(window: &TestWindow, cx: &mut TestAppContext) -> String {
    window.typed("word ", cx);
    cx.executor().advance_clock(SAVE_DELAY);
    cx.run_until_parked();
    let note = window.on_disk("Note.md").unwrap();
    assert!(note.contains("word"));
    let (_, editor) = note.split_once("editor: ").unwrap();
    editor.split_once('\n').unwrap().0.to_owned()
}

fn name_of(user: &str, window: &TestWindow, cx: &mut TestAppContext) -> (String, bool) {
    let vault = window.vault(cx);
    let properties = cx.update(|cx| VaultProperties::of(&vault, cx));
    let authors = properties.read_with(cx, |properties, _| properties.authors().clone());
    match authors.resolve(user) {
        Actor::Person { person, is_current } => (person.label.clone(), is_current),
        actor => panic!("{user} is {actor:?}"),
    }
}

#[gpui::test]
fn notes_know_which_account_edits_them(cx: &mut TestAppContext) {
    let server = TestServer::new(Arc::new(SystemClock));
    let local = Owner::local(&server, EDITED, cx);
    local.window.open_note("Note.md", cx);
    let device = format!("device:{}", cx.update(AppStore::device));
    assert_eq!(editor_after_typing(&local.window, cx), device);

    let user = |client: &Client| client.account().unwrap().unwrap().user_id.to_string();
    let ada = user(&local.there);
    let owner = local.link(cx);
    assert_eq!(editor_after_typing(&owner.window, cx), ada);
    assert_eq!(name_of(&ada, &owner.window, cx), (OWNER.to_owned(), true));

    let account = owner.sync.read_with(cx, |sync, _| sync.account().cloned());
    let account = account.unwrap();
    let left = account.update(cx, |account, cx| account.sign_out(cx));
    cx.spawn(async move |_| left.await.unwrap()).detach();
    until("nobody signed in", cx, |cx| {
        account.read_with(cx, |account, _| account.signed_in().is_none())
    });
    assert_eq!(editor_after_typing(&owner.window, cx), device);

    registered(&server, MEMBER, Arc::new(MemorySecrets::default()));
    let password = Password::new(PASSWORD.to_owned());
    account.update(cx, |account, cx| {
        account.client().sign_in(MEMBER, &password).unwrap();
        account.reload(cx);
    });
    until("the other account", cx, |cx| {
        account.read_with(cx, |account, _| account.signed_in().is_some())
    });
    // The vault stays with its own person.
    assert_eq!(editor_after_typing(&owner.window, cx), device);
}

#[gpui::test]
fn a_manager_opens_what_is_left_of_a_deleted_note(cx: &mut TestAppContext) {
    let server = TestServer::new(Arc::new(SystemClock));
    let owner = Owner::new(&server, cx);
    let sync = owner.sync.clone();
    let has_rule = || {
        let rules = server.path_rules(&owner.vault);
        rules.iter().any(|rule| rule.path == NOTE)
    };
    until("the note on the server", cx, |cx| {
        sync.read_with(cx, |sync, _| sync.status().phase == Phase::UpToDate)
            && !server.files(&owner.vault).is_empty()
    });
    let (access, access_cx) = cx
        .add_window_view(|window, cx| AccessView::new(&sync, &vault_path(NOTE), false, window, cx));
    access.update(access_cx, |access, cx| access.restrict(true, cx));
    until("the restricted note", access_cx, |cx| {
        sync.read_with(cx, |sync, _| {
            let rules = &sync.overview().unwrap().rules.items;
            rules.iter().any(|rule| rule.path == NOTE)
        })
    });

    let vault = owner.window.vault(cx);
    let config = vault.read_with(cx, |vault, _| vault.config().clone());
    let trashed = vault.update(cx, |vault, cx| vault.trash(vault_path(NOTE), cx));
    cx.run_until_parked();
    cx.foreground_executor().block_test(trashed).unwrap();
    until("the deleted note", cx, |_| {
        server.files(&owner.vault).is_empty() && has_rule()
    });

    cx.update(|cx| cx.reset_prompt_builder());
    let (_page, page_cx) = cx.add_window_view(|window, cx| MembersPage::new(&config, window, cx));
    page_cx.simulate_resize(size(px(760.), px(2400.)));
    press_at("members.part", 0.9, page_cx);
    let open = "members.open-Secret/Plan.md";
    until("the deleted note on the page", page_cx, |cx| {
        let mut cx = VisualTestContext::from_window(cx.windows().pop().unwrap(), cx);
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        cx.debug_bounds(open).is_some()
    });
    press(open, page_cx);
    page_cx.simulate_prompt_answer("Remove Restriction");
    until("the open versions", page_cx, |_| !has_rule());
}
