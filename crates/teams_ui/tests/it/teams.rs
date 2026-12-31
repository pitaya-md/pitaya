use std::{
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use gpui::{App, Keystroke, Modifiers, TestAppContext, VisualTestContext, point, px, size};
use pretty_assertions::assert_eq;
use secrets::{MemorySecrets, Password, Secret, SecretStore};
use settings_ui::{SettingsWindow, open_settings};
use sync::{Role, VaultId, wire::EncryptionMode};
use sync_client::{Client, ClientOptions, DeviceInfo, NewVault, SystemClock, TeamInviteKey};
use sync_test_server::TestServer;
use sync_ui::{SyncAccount, SyncServices};
use teams_ui::{NotATeamLink, TeamLink};
use test_window::TestWindow;

const SERVER: &str = "https://sync.invalid";
const ADA: &str = "ada@example.org";
const EVE: &str = "eve@example.org";

fn device() -> DeviceInfo {
    DeviceInfo {
        name: "Computer".to_owned(),
        kind: "macos".to_owned(),
    }
}

fn registered(server: &TestServer, email: &str, secrets: Arc<dyn SecretStore>) -> Client {
    let client = Client::new(ClientOptions {
        server: SERVER.parse().unwrap(),
        device: device(),
        transport: Arc::new(server.clone()),
        secrets,
        clock: Arc::new(SystemClock),
    });
    let password = Password::new("correct horse battery".to_owned());
    client.register(email, &password, "").unwrap();
    client
}

/// The settings window of the app.
struct Settings<'a>(&'a mut VisualTestContext);

impl Settings<'_> {
    fn shows(&mut self, name: &'static str) -> bool {
        self.0.run_until_parked();
        self.0.update(|window, _| window.refresh());
        self.0.debug_bounds(name).is_some()
    }

    fn until(&mut self, what: &str, mut is_done: impl FnMut(&mut Self) -> bool) {
        let end = Instant::now() + Duration::from_secs(20);
        while !is_done(self) {
            assert!(Instant::now() < end, "waited too long for {what}");
            thread::sleep(Duration::from_millis(10));
            self.0.run_until_parked();
        }
    }

    fn click(&mut self, name: &'static str) {
        self.until(name, |settings| settings.shows(name));
        let place = self.0.debug_bounds(name).unwrap().center();
        self.0.simulate_click(place, Modifiers::none());
        self.0.run_until_parked();
    }

    fn fill(&mut self, name: &'static str, text: &str) {
        self.click(name);
        self.0.simulate_input(text);
    }

    fn show(&mut self, page: &str) {
        self.0.update(|_, cx| {
            let page = page.to_owned();
            cx.defer(move |cx| open_settings(Some(&page), cx));
        });
        self.0.run_until_parked();
    }
}

#[gpui::test]
fn an_owner_makes_a_team_and_decides_who_opens_its_vaults(cx: &mut TestAppContext) {
    let server = TestServer::new(Arc::new(SystemClock));
    let secrets = Arc::new(MemorySecrets::default());
    let ada = registered(&server, ADA, secrets.clone());
    let eve = registered(&server, EVE, Arc::new(MemorySecrets::default()));
    let eve_id = eve.profile().unwrap().id;
    let services = SyncServices {
        official: Some(SERVER.parse().unwrap()),
        plans: None,
        device: device(),
        transport: Arc::new(server),
        secrets,
        clock: Arc::new(SystemClock),
    };
    let init = |cx: &mut App| {
        cx.set_global(services);
        history_ui::init(cx).unwrap();
        sync_ui::init(cx).unwrap();
        teams_ui::init(cx).unwrap();
    };
    let _app = TestWindow::new(&[("Note.md", "")], init, cx);
    cx.update(|cx| {
        cx.reset_prompt_builder();
        let account = SyncAccount::on(&SERVER.parse().unwrap(), cx);
        account.update(cx, SyncAccount::load);
        open_settings(Some("teams.join"), cx);
    });
    cx.run_until_parked();
    let window = cx.windows().into_iter();
    let mut window = window.filter_map(|window| window.downcast::<SettingsWindow>());
    let window = window.next().unwrap();
    let mut window = VisualTestContext::from_window(window.into(), cx);
    window.simulate_resize(size(px(1000.), px(1200.)));
    let mut settings = Settings(&mut window);

    settings.show("teams.join");
    settings.until("the account", |settings| {
        settings.show("teams.join");
        settings.shows("teams.name")
    });
    settings.fill("teams.name", "Kitchen");
    settings.click("teams.create");
    settings.until("the page of the team", |settings| {
        settings.shows("team.part")
    });
    let team = ada.teams().unwrap().items.remove(0);
    assert_eq!(team.name, "Kitchen");

    let folder = tempfile::tempdir().unwrap();
    settings.click("team.new-vault");
    settings.fill("vault.name", "Recipes");
    settings.click("start.change");
    settings
        .0
        .simulate_path_prompt_response(|_| Some(vec![folder.path().to_owned()]));
    settings.click("vault.create");
    settings.until("the new vault", |settings| !settings.shows("vault.create"));
    assert!(folder.path().join("Recipes").is_dir());
    let made = ada.team_vaults(&team.id).unwrap().items;
    assert_eq!(made.len(), 1);
    assert_eq!(made[0].name, "Recipes");

    let vaults = [("menu", "Menu"), ("cellar", "Cellar")].map(|(id, name)| {
        let id = VaultId::new(id);
        ada.create_vault(&NewVault {
            id: &id,
            name,
            encryption_mode: EncryptionMode::Managed,
            team: Some(&team.id),
        })
        .unwrap();
        id
    });
    settings.show("teams.join");
    settings.show(&format!("team.{}", team.id));
    settings.until("the vaults", |settings| settings.shows("team.access-Menu"));
    settings.until("the vault of this computer", |settings| {
        settings.shows("team.open-Recipes")
    });
    settings.click("team.download-Menu");
    let menu = folder.path().join("Menu");
    settings
        .0
        .simulate_new_path_selection(|_| Some(menu.clone()));
    settings.until("the download", |settings| settings.shows("team.open-Menu"));
    assert!(menu.join(".pitaya/sync.json").exists());
    let part = settings.0.debug_bounds("team.part").unwrap();
    settings.0.simulate_click(part.center(), Modifiers::none());
    settings.click("team.invite");
    settings.fill("team-invite.emails", "eve@example.org, bob@example.org");
    settings.click("team-invite.vault-Cellar");
    settings.click("team-invite.send");
    settings.click("team-invite.copy-eve@example.org");
    let link = settings.0.read_from_clipboard().unwrap().text().unwrap();
    settings.click("team-invite.done");
    let link: TeamLink = link.parse().unwrap();
    eve.accept_team_invite(TeamInviteKey::Token(&link.token))
        .unwrap();
    let role = |vault: &VaultId| eve.vault(vault).ok().map(|vault| vault.role);
    assert_eq!(vaults.each_ref().map(role), [Some(Role::Editor), None]);
    assert_eq!(ada.sent_team_invites(&team.id).unwrap().items.len(), 1);

    settings.show("teams.join");
    settings.show(&format!("team.{}", team.id));
    settings.click("team.access-Cellar");
    settings.click("access.eve@example.org");
    settings.click("access.save");
    settings.until("access to the cellar", |_| {
        role(&vaults[1]) == Some(Role::Editor)
    });

    settings.until("the end of the change", |settings| {
        !settings.shows("access.save")
    });
    let part = settings.0.debug_bounds("team.part").unwrap();
    settings.0.simulate_click(part.center(), Modifiers::none());
    settings.click("team.role-eve@example.org");
    settings.click("person.vault-Menu");
    settings.click("person.save");
    settings.until("the end of the access", |_| role(&vaults[0]).is_none());
    settings.until("the end of the change", |settings| {
        !settings.shows("person.save")
    });
    settings.click("team.role-eve@example.org");
    settings.click("person.remove");
    settings.0.simulate_prompt_answer("Remove from Team");
    settings.until("one person in the team", |_| {
        let members = ada.team_members(&team.id).unwrap().items;
        !members.iter().any(|member| member.user_id == eve_id)
    });
    assert_eq!(role(&vaults[1]), None);

    let part = settings.0.debug_bounds("team.part").unwrap();
    let last = point(part.right() - px(20.), part.center().y);
    settings.0.simulate_click(last, Modifiers::none());
    settings.fill("team.name", "");
    // The second name is there while the first one is on its way.
    for key in ["end", "s", "enter", "!", "enter"] {
        let key = Keystroke::parse(key).unwrap();
        settings
            .0
            .update(|window, cx| window.dispatch_keystroke(key, cx));
    }
    settings.until("the last name", |_| {
        ada.teams().unwrap().items[0].name == "Kitchens!"
    });

    let first = point(part.left() + px(20.), part.center().y);
    settings.0.simulate_click(first, Modifiers::none());
    settings.until("the vaults", |settings| settings.shows("team.new-vault"));
    let vaults = ada.vaults().unwrap().len();
    ada.delete_team(&team.id).unwrap();
    settings.click("team.new-vault");
    settings.fill("vault.name", "Too Late");
    settings.click("start.change");
    settings
        .0
        .simulate_path_prompt_response(|_| Some(vec![folder.path().to_owned()]));
    settings.click("vault.create");
    settings.click("problem: “Kitchens!” is not available any more, so it cannot get the vault");
    assert!(!folder.path().join("Too Late").exists());
    assert_eq!(ada.vaults().unwrap().len(), vaults);
}

#[test]
fn a_link_to_a_team_names_its_server() {
    let link = TeamLink {
        token: Secret::new("a-b_1".to_owned()),
        server: Some("https://notes.example/sync".parse().unwrap()),
    };
    for text in [
        " https://notes.example/sync/team-invite/a-b_1 ",
        "https://notes.example/sync/team-invite/a-b_1?from=mail#top",
        "pitaya://team-invite/a-b_1?server=https%3A%2F%2Fnotes.example%2Fsync",
    ] {
        assert_eq!(text.parse().as_ref(), Ok(&link), "{text}");
    }
    for text in [
        "a-b_1",
        "https://notes.example/invite/a-b_1",
        "https://notes.example/team-invite/",
        "https://notes.example/team-invite/a%2Fb",
        "pitaya://team-invite/a-b_1?server=nowhere",
    ] {
        assert_eq!(text.parse::<TeamLink>(), Err(NotATeamLink), "{text}");
    }
}
