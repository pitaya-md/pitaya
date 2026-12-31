use std::{fs, ops::DerefMut, path::Path};

use gpui::{TestAppContext, VisualTestContext, WindowHandle, px, size};
use pretty_assertions::assert_eq;
use settings_ui::DeviceConfig;
use sync_test_server::{Recorded, Rules, TestServer};
use tempfile::TempDir;
use workspace::{AppStore, Shell, open_app_link};

use crate::computers::{
    EMAIL, OtherComputer, PASSWORD, PLANS, Screen, address, register, server, services, until,
    wait_for_file,
};

const PLAN: &str = "# Plan\n\nCall Ada.\n";

/// An app that knows no vault yet.
struct NewComputer {
    screen: Screen<'static>,
    shell: WindowHandle<Shell>,
    folder: TempDir,
    _data: TempDir,
}

impl NewComputer {
    fn new(server: &TestServer, cx: &mut TestAppContext) -> Self {
        let data = tempfile::tempdir().unwrap();
        cx.executor().allow_parking();
        let services = services(server);
        cx.update(|cx| {
            ui::init(cx);
            DeviceConfig::init(data.path(), cx);
            workspace::init(AppStore::load(data.path().join("state.json")), cx);
            onboarding::init(cx).unwrap();
            cx.set_global(services);
            history_ui::init(cx).unwrap();
            sync_ui::init(cx).unwrap();
        });
        let shell = cx.add_window(Shell::new);
        let cx = VisualTestContext::from_window(shell.into(), cx).into_mut();
        cx.simulate_resize(size(px(1000.), px(1200.)));
        cx.run_until_parked();
        Self {
            screen: Screen {
                cx,
                server: server.clone(),
            },
            shell,
            folder: tempfile::tempdir().unwrap(),
            _data: data,
        }
    }

    fn choose_place(&mut self) {
        self.screen.click("start.change");
        let folder = self.folder.path().to_owned();
        self.screen
            .cx
            .simulate_path_prompt_response(|_| Some(vec![folder]));
        self.screen.cx.run_until_parked();
    }

    /// Does in the browser what the person would.
    fn sign_in_in_the_browser(&mut self) {
        self.sign_in_in_the_browser_as(EMAIL);
    }

    fn sign_in_in_the_browser_as(&mut self, email: &str) {
        self.screen.wait_for("start.has-code");
        self.screen.come_back_as(email, PASSWORD);
    }

    fn unlock(&mut self) {
        self.screen.wait_for("start.password");
        self.screen.fill("start.password", PASSWORD);
        self.screen.click("start.go");
    }

    fn wait_for_vault(&mut self, folder: &Path) {
        let folder = folder.canonicalize().unwrap();
        for _ in 0..2000 {
            self.screen.cx.run_until_parked();
            let shell = self.shell;
            let open = shell.read_with(self.screen.cx, |shell, cx| {
                let workspace = shell.workspace()?;
                let vault = workspace.read(cx).vault().read(cx);
                Some(vault.vault().location().to_owned())
            });
            if open.unwrap().is_some_and(|open| open == folder) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("the vault did not open");
    }
}

fn new_server() -> TestServer {
    let server = server();
    server.set_rules(Rules {
        leads_in: true,
        ..Rules::default()
    });
    server
}

#[gpui::test]
fn a_vault_of_the_account_comes_to_a_new_computer(cx: &mut TestAppContext) {
    let server = new_server();
    let other = OtherComputer::create(&server, &[("Plan.md", PLAN)]);
    let mut computer = NewComputer::new(&server, cx);
    computer.screen.click("start.from-account");
    computer.sign_in_in_the_browser();
    let row = other.row();
    computer.screen.wait_for(row);
    fs::create_dir(computer.folder.path().join("Notes")).unwrap();
    computer.screen.click(row);
    computer.screen.wait_for("start.password");
    computer.screen.fill("start.password", "not the password");
    computer.screen.click("start.go");
    computer.screen.wait_for("start.problem");
    computer.unlock();
    computer.screen.wait_for("start.change");
    computer.choose_place();
    computer.screen.click("start.go");
    computer.screen.wait_until_gone("start.change");
    let folder = computer.folder.path().join("Notes 2");
    let known = computer.screen.cx.update(|_, cx| {
        let vaults = AppStore::state(cx).vaults.iter();
        vaults.map(|vault| vault.path.clone()).collect::<Vec<_>>()
    });
    assert!(known.contains(&folder), "a closed window forgets nothing");
    computer.screen.click("start.go");

    computer.wait_for_vault(&folder);
    wait_for_file(&folder.join("Plan.md"), PLAN, computer.screen.cx);
    assert!(!server.has_seen(PASSWORD));
}

#[gpui::test]
fn a_new_vault_goes_to_the_account_once_it_has_a_plan(cx: &mut TestAppContext) {
    let server = new_server();
    let mut computer = NewComputer::new(&server, cx);
    computer.screen.click("start.from-account");
    computer.sign_in_in_the_browser();
    server.set_plan(EMAIL, false);
    computer.screen.wait_for("start.create");
    computer.screen.click("start.create");
    computer.choose_place();
    computer.screen.click("start.go");
    computer.screen.click("start.go");
    computer.screen.click("sync.mode-private");
    computer.screen.click("start.go");
    computer.unlock();
    computer.screen.wait_for("start.new-key");
    computer.screen.click("start.go");
    assert!(
        computer.screen.shows("start.new-key"),
        "it is not saved yet"
    );
    computer.screen.click("start.key-saved");
    computer.screen.click("start.go");

    computer.screen.wait_for("start.plans");
    computer.screen.click("start.plans");
    assert_eq!(computer.screen.opened_address().as_deref(), Some(PLANS));
    server.set_plan(EMAIL, true);
    computer.screen.click("start.add-again");
    let folder = computer.folder.path().join("My Notes");
    computer.wait_for_vault(&folder);
    let other = OtherComputer::join(&server, &[]);
    let welcome = "Welcome to Pitaya.md";
    let text = fs::read_to_string(folder.join(welcome)).unwrap();
    other.wait_for(welcome, &text);
}

#[gpui::test]
fn a_standard_vault_starts_without_a_password(cx: &mut TestAppContext) {
    let server = new_server();
    let mut computer = NewComputer::new(&server, cx);
    computer.screen.click("start.from-account");
    computer.sign_in_in_the_browser();
    computer.screen.wait_for("start.create");
    computer.screen.click("start.create");
    computer.choose_place();
    computer.screen.click("start.go");
    computer.screen.click("start.go");
    computer.screen.wait_for("sync.mode-standard");
    computer.screen.click("start.go");
    let folder = computer.folder.path().join("My Notes");
    computer.wait_for_vault(&folder);
    let welcome = "Welcome to Pitaya.md";
    let text = fs::read_to_string(folder.join(welcome)).unwrap();
    OtherComputer::join(&server, &[]).wait_for(welcome, &text);
}

#[gpui::test]
fn an_invitation_leads_from_its_link_to_the_notes(cx: &mut TestAppContext) {
    const EVE: &str = "eve@example.org";
    let server = new_server();
    let other = OtherComputer::create(&server, &[("Plan.md", PLAN)]);
    register(&server, EVE);
    let mut computer = NewComputer::new(&server, cx);
    let link = other.invite("bob@example.org");
    let (address, key) = link.split_once("#k=").unwrap();
    let (_, token) = address.rsplit_once('/').unwrap();
    let opened = format!("pitaya://invite/{token}?server=https://sync.invalid#k={key}");
    let app: &mut TestAppContext = computer.screen.cx.deref_mut();
    app.update(|cx| open_app_link(&opened, cx));
    computer.screen.wait_for("start.go");
    let has_asked = |asked: &Recorded| asked.target.contains("/invites/");
    assert!(!server.requests().iter().any(has_asked), "nobody agreed");

    computer.screen.click("start.go");
    computer.sign_in_in_the_browser_as(EVE);
    computer.screen.wait_for("start.not-now");
    computer.screen.click("start.go");
    computer.unlock();
    computer.screen.wait_for("start.my-vaults");

    computer.screen.click("start.go");
    let link = other.invite(EVE);
    computer.screen.fill("start.invite-link", &link);
    computer.screen.click("start.go");
    computer.screen.wait_for("start.not-now");
    computer.screen.click("start.go");
    computer.screen.wait_for("start.change");
    computer.choose_place();
    computer.screen.click("start.go");
    computer.screen.wait_until_gone("start.change");
    computer.screen.click("start.go");
    let folder = computer.folder.path().join("Notes");
    computer.wait_for_vault(&folder);
    wait_for_file(&folder.join("Plan.md"), PLAN, computer.screen.cx);
    let (_, key) = link.split_once("#k=").unwrap();
    assert!(!server.has_seen(key), "the server saw the key of the link");
}

#[gpui::test]
fn an_ended_access_leads_back_to_the_account(cx: &mut TestAppContext) {
    let server = new_server();
    let other = OtherComputer::create(&server, &[("Plan.md", PLAN)]);
    let mut computer = NewComputer::new(&server, cx);
    computer.screen.click("start.from-account");
    computer.sign_in_in_the_browser();
    let row = other.row();
    computer.screen.wait_for(row);
    computer.screen.click(row);
    computer.screen.wait_for("start.forgot");
    computer.screen.click("start.forgot");
    let forgotten = format!("{}/account#forgot=ada%40example.org", address());
    until("the page", || {
        computer.screen.cx.run_until_parked();
        computer.screen.opened_address().as_ref() == Some(&forgotten)
    });
    computer.unlock();
    computer.screen.wait_for("start.change");

    other.sign_this_computer_out(PASSWORD);
    server.expire_access_tokens();
    computer.screen.click("start.go");
    computer.screen.wait_for("start.without-sync");
    computer.screen.click("start.go");
    computer.screen.wait_for("start.has-code");
}
