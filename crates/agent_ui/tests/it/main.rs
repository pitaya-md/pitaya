#![allow(
    clippy::unwrap_used,
    reason = "helpers outside #[test] functions unwrap too"
)]

use std::{fs, path::Path, sync::Arc};

use agent_setup::Places;
use agent_ui::{AgentMemory, AgentProgram, MemoryPage, Section};
use gpui::{
    App, Entity, Modifiers, MouseDownEvent, MouseUpEvent, PlatformInput, TestAppContext,
    VisualTestContext,
};
use memory::{
    Access, AgentId, Grant, Kind, MemoryId, Mode, Reach, Status,
    store::{NewMemory, RunId, Settings, Store, TextEdit, Verdict, connect, turn_off, turn_on},
};
use pretty_assertions::assert_eq;
use secrets::MemorySecrets;
use settings_ui::{SettingsWindow, open_settings};
use sync_client::{DeviceInfo, SystemClock};
use sync_test_server::TestServer;
use sync_ui::SyncServices;
use test_window::{TestWindow, vault_path};
use vault::Vault;
use workspace::Commands;

mod cloud;

const PLAN: &str = "One\n\nTwo\n\nThree\n";

struct Agent {
    window: TestWindow,
    store: Store,
    access: Access,
}

fn init(cx: &mut App) {
    cx.set_global(SyncServices {
        official: None,
        plans: None,
        device: DeviceInfo {
            name: "Computer".to_owned(),
            kind: "linux".to_owned(),
        },
        transport: Arc::new(TestServer::new(Arc::new(SystemClock))),
        secrets: Arc::new(MemorySecrets::default()),
        clock: Arc::new(SystemClock),
    });
    agent_ui::init(cx).unwrap();
}

impl Agent {
    fn new(cx: &mut TestAppContext) -> Self {
        let window = TestWindow::new(&[("Work/Plan.md", PLAN)], init, cx);
        let vault: Vault = window
            .vault(cx)
            .read_with(cx, |open, _| open.vault().clone());
        turn_on(&vault).unwrap();
        let id = AgentId::parse("codex").unwrap();
        let grant = Grant::new(Mode::Suggest, Reach::These(vec![vault_path("Work")]));
        connect(&vault, &id, &grant).unwrap();
        let settings = Settings::read(vault.location()).unwrap();
        let access = settings.access(&id).unwrap();
        Self {
            window,
            store: Store::new(vault),
            access,
        }
    }

    fn suggest(&self, edits: &[(&str, &str)]) {
        let edits: Vec<_> = edits
            .iter()
            .map(|(old, new)| TextEdit {
                old: (*old).to_owned(),
                new: (*new).to_owned(),
            })
            .collect();
        self.store
            .suggest(&self.access, &vault_path("Work/Plan.md"), &edits, None)
            .unwrap();
    }

    fn refresh(&self, cx: &mut TestAppContext) {
        let open = self.window.vault(cx);
        let memory = cx.update(|cx| AgentMemory::of(&open, cx));
        memory.update(cx, AgentMemory::refresh);
        cx.run_until_parked();
    }

    fn review(&self, cx: &mut TestAppContext) {
        self.refresh(cx);
        self.window.update(cx, |_, window, cx| {
            let command = Commands::get("agents.review", cx).unwrap();
            window.dispatch_action(command.action().boxed_clone(), cx);
        });
        cx.run_until_parked();
        assert!(self.window.shows("memory-page", cx));
    }

    fn show(&self, section: Section, cx: &mut TestAppContext) {
        let page = self.page(cx);
        self.window.update(cx, |_, window, cx| {
            page.update(cx, |page, cx| page.show_section(section, window, cx));
        });
        cx.run_until_parked();
    }

    fn page(&self, cx: &TestAppContext) -> Entity<MemoryPage> {
        let workspace = self.window.workspace(cx);
        workspace.read_with(cx, |workspace, cx| {
            let pane = workspace.pane().read(cx);
            pane.active_item().unwrap().downcast().unwrap()
        })
    }

    fn remember(&self, store: &Store, title: &str, text: &str) -> (MemoryId, String) {
        let memory = NewMemory::new(Kind::Fact, title, text, None).unwrap();
        let written = store.create(&self.access, &memory, &[], &[]).unwrap();
        (written.memory, written.path.to_string())
    }

    fn plan(&self) -> String {
        self.window.on_disk("Work/Plan.md").unwrap()
    }
}

#[gpui::test]
fn the_hunks_that_the_person_left_out_do_not_reach_the_note(cx: &mut TestAppContext) {
    let agent = Agent::new(cx);
    agent.suggest(&[("One", "Um"), ("Two", "Dois"), ("Three", "Tres")]);
    agent.review(cx);
    agent.window.click("agents.hunk-1", cx);
    let new = vault_path("Work/New.md");
    agent
        .store
        .suggest_note(&agent.access, &new, "New", None)
        .unwrap();
    agent.refresh(cx);
    agent.window.keys("down up", cx);
    agent.window.click("agents.accept", cx);
    assert_eq!(agent.plan(), "Um\n\nTwo\n\nTres\n");
    assert_eq!(agent.window.on_disk("Work/New.md"), None);
    agent.window.click("agents.accept", cx);
    assert_eq!(agent.window.on_disk("Work/New.md").unwrap(), "New");
    assert!(agent.window.shows("memory.nothing", cx));
    assert_eq!(agent.store.suggestions().unwrap(), []);
}

/// The text is only in the editor, so neither the agent nor the disk knows of it.
#[gpui::test]
fn a_suggestion_does_not_go_over_what_the_person_is_typing(cx: &mut TestAppContext) {
    let agent = Agent::new(cx);
    agent.suggest(&[("Two", "Dois")]);
    agent.window.open_note("Work/Plan.md", cx);
    let document = agent.window.document(cx);
    agent.review(cx);
    document.update(cx, |document, cx| {
        let buffer = document.buffer().clone();
        buffer
            .update(cx, |buffer, cx| buffer.edit([(5..5, "Mine. ")], cx))
            .unwrap();
    });
    agent.window.click("agents.accept", cx);
    let mine = PLAN.replace("Two", "Mine. Two");
    assert_eq!(agent.plan(), mine);
    let shown = document.read_with(cx, |document, cx| {
        document.buffer().read(cx).snapshot().to_string()
    });
    assert_eq!(shown, mine);
    assert_eq!(agent.store.suggestions().unwrap().len(), 1);
    assert!(agent.window.shows("agents.obstacle", cx));
    assert!(!agent.window.shows("agents.accept", cx));
}

#[gpui::test]
fn a_new_memory_is_kept_or_goes_to_the_trash(cx: &mut TestAppContext) {
    let agent = Agent::new(cx);
    for (answer, is_kept) in [("agents.accept", true), ("agents.reject", false)] {
        let memory = NewMemory::new(Kind::Fact, "Zebras", "They are striped.", None).unwrap();
        let written = agent
            .store
            .create(&agent.access, &memory, &[], &[])
            .unwrap();
        agent.review(cx);
        agent.window.click(answer, cx);
        let note = agent.window.on_disk(written.path.as_str());
        assert_eq!(note.is_some(), is_kept);
        assert_eq!(agent.store.unreviewed().unwrap(), []);
    }
}

#[gpui::test]
fn a_double_click_answers_only_what_the_person_read(cx: &mut TestAppContext) {
    let agent = Agent::new(cx);
    for title in ["Lions", "Zebras"] {
        agent.remember(&agent.store, title, "They run.");
    }
    agent.review(cx);
    let window = agent
        .window
        .update(cx, |_, window, _| window.window_handle());
    let mut visual = VisualTestContext::from_window(window, cx);
    let position = visual.debug_bounds("agents.accept").unwrap().center();
    for click_count in [1, 2] {
        visual.simulate_event(MouseDownEvent {
            position,
            click_count,
            ..Default::default()
        });
        visual.simulate_event(MouseUpEvent {
            position,
            click_count,
            ..Default::default()
        });
        visual.run_until_parked();
    }
    assert_eq!(agent.store.unreviewed().unwrap().len(), 1);
    agent.window.click("agents.accept", cx);
    assert_eq!(agent.store.unreviewed().unwrap(), []);
}

#[gpui::test]
fn a_corrected_text_is_accepted_and_never_goes_over_a_newer_one(cx: &mut TestAppContext) {
    let agent = Agent::new(cx);
    let (memory, path) = agent.remember(&agent.store, "Zebras", "They are striped.");
    agent.review(cx);
    agent.window.click("agents.correct", cx);
    agent.window.typed("Mine.", cx);
    let newer = TextEdit {
        old: "striped".to_owned(),
        new: "grey".to_owned(),
    };
    agent.store.update(&agent.access, memory, &[newer]).unwrap();
    agent.refresh(cx);
    agent.window.click("agents.accept-text", cx);
    let note = agent.window.on_disk(&path).unwrap();
    assert!(note.contains("grey") && !note.contains("Mine."), "{note}");
    assert!(agent.window.shows("memory.correction", cx));

    agent.window.click("agents.cancel", cx);
    agent.window.click("agents.correct", cx);
    agent.window.typed("Mine.", cx);
    agent.window.click("agents.accept-text", cx);
    let note = agent.window.on_disk(&path).unwrap();
    assert!(note.contains("grey.") && note.contains("Mine."), "{note}");
    assert_eq!(agent.store.unreviewed().unwrap(), []);
    assert!(!agent.window.shows("memory.correction", cx));
}

#[gpui::test]
fn a_corrected_text_follows_its_memory_to_another_name(cx: &mut TestAppContext) {
    let agent = Agent::new(cx);
    let (_, path) = agent.remember(&agent.store, "Zebras", "They are striped.");
    agent.review(cx);
    agent.window.click("agents.correct", cx);
    agent.window.typed("Mine.", cx);
    let vault = agent.window.vault(cx);
    let vault = vault.read_with(cx, |open, _| open.vault().clone());
    let renamed = vault_path("Memory/Horses.md");
    vault.rename(&vault_path(&path), &renamed).unwrap();
    agent.refresh(cx);
    assert!(agent.window.shows("memory.correction", cx));
    agent.window.click("agents.accept-text", cx);
    let note = agent.window.on_disk(renamed.as_str()).unwrap();
    assert!(note.contains("Mine."), "{note}");
    assert_eq!(agent.store.unreviewed().unwrap(), []);
    assert!(!agent.window.shows("memory.correction", cx));
}

#[gpui::test]
fn a_run_is_undone_only_after_the_person_said_so(cx: &mut TestAppContext) {
    let agent = Agent::new(cx);
    let vault = agent.window.vault(cx);
    let vault = vault.read_with(cx, |open, _| open.vault().clone());
    let store = Store::for_run(vault, RunId::begin());
    let (memory, first) = agent.remember(&store, "Zebras", "They are striped.");
    let edit = TextEdit {
        old: "striped".to_owned(),
        new: "grey".to_owned(),
    };
    store.update(&agent.access, memory, &[edit]).unwrap();
    let (_, second) = agent.remember(&store, "Lions", "They roar.");
    agent.review(cx);
    agent.show(Section::History, cx);
    cx.update(|cx| cx.reset_prompt_builder());
    agent.window.click("memory.undo-all", cx);
    agent.window.answer("Cancel", cx);
    assert!(agent.window.on_disk(&first).is_some());
    agent.window.click("memory.undo-all", cx);
    agent.window.answer("Undo All", cx);
    assert_eq!(agent.window.on_disk(&first), None);
    assert_eq!(agent.window.on_disk(&second), None);
    assert!(!agent.window.shows("memory.undo-all", cx));
}

#[gpui::test]
fn the_person_decides_which_of_two_memories_is_true(cx: &mut TestAppContext) {
    let agent = Agent::new(cx);
    let (old, _) = agent.remember(&agent.store, "Friday", "Said in the plan.");
    let memory = NewMemory::new(Kind::Fact, "Monday", "Said in the chat.", None).unwrap();
    let verdicts = [Verdict::Disagrees(old)];
    let new = agent.store.create(&agent.access, &memory, &[], &verdicts);
    let new = new.unwrap().memory;
    let active = || {
        let memories = agent.store.memories().unwrap().into_iter();
        let active = memories.filter(|stored| stored.memory.status == Status::Active);
        active.map(|stored| stored.memory.id).collect::<Vec<_>>()
    };
    agent.review(cx);
    assert!(!agent.window.shows("memory.next", cx));
    agent.window.click("memory.keep-old", cx);
    assert_eq!(active(), [old]);
    assert!(agent.window.shows("memory.nothing", cx));

    agent.window.click("memory.undo-last", cx);
    assert_eq!(active(), [old, new]);
    agent.window.click("memory.keep-old-note", cx);
    assert_eq!(active(), [old, new]);
    agent.review(cx);
    agent.window.keys("tab enter", cx);
    assert_eq!(active(), [old]);
    agent.window.click("memory.undo-last", cx);
    agent.window.click("memory.keep-both", cx);
    assert_eq!(active(), [old, new]);
    assert_eq!(agent.store.doubts().unwrap(), []);
    assert!(agent.window.shows("memory.nothing", cx));
}

fn settings_window(cx: &TestAppContext) -> VisualTestContext {
    let mut windows = cx.windows().into_iter();
    let settings = windows.find_map(|window| window.downcast::<SettingsWindow>());
    VisualTestContext::from_window(settings.unwrap().into(), cx)
}

fn wait_for(path: &Path, needle: &str, cx: &mut VisualTestContext) -> String {
    for _ in 0..50 {
        cx.run_until_parked();
        if let Ok(text) = fs::read_to_string(path)
            && text.contains(needle)
        {
            return text;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    fs::read_to_string(path).unwrap_or_default()
}

fn click(name: &'static str, cx: &mut VisualTestContext) {
    cx.run_until_parked();
    let place = cx.debug_bounds(name).expect(name).center();
    cx.simulate_click(place, Modifiers::none());
    cx.run_until_parked();
}

/// Without the work that the click starts.
fn press(name: &'static str, cx: &mut VisualTestContext) {
    let position = cx.debug_bounds(name).expect(name).center();
    cx.update(|window, cx| {
        let down = MouseDownEvent {
            position,
            click_count: 1,
            ..MouseDownEvent::default()
        };
        let up = MouseUpEvent {
            position,
            click_count: 1,
            ..MouseUpEvent::default()
        };
        window.dispatch_event(PlatformInput::MouseDown(down), cx);
        window.dispatch_event(PlatformInput::MouseUp(up), cx);
    });
}

#[gpui::test]
fn an_agent_is_connected_and_disconnected_in_the_settings(cx: &mut TestAppContext) {
    let agent = Agent::new(cx);
    agent.refresh(cx);
    let home = tempfile::tempdir().unwrap();
    let file = home.path().join(".cursor/mcp.json");
    let places = Places {
        home: home.path().to_owned(),
        ..Places::default()
    };
    fs::create_dir(home.path().join(".cursor")).unwrap();
    let vault = agent
        .window
        .vault(cx)
        .read_with(cx, |open, _| open.vault().clone());
    cx.update(|cx| {
        let program = AgentProgram::this_app(None).unwrap();
        cx.set_global(program.with_places(places));
        open_settings(Some("agents"), cx);
    });
    cx.run_until_parked();
    let cx = &mut settings_window(cx);
    let id = AgentId::parse("cursor").unwrap();
    let grant = || {
        let settings = Settings::read(vault.location()).unwrap();
        settings.agents().get(&id).cloned()
    };

    click("agents.add", cx);
    click("agents.add-cursor", cx);
    click("agents.continue", cx);
    click("agents.change", cx);
    assert_eq!(grant(), None);
    assert!(!file.exists());
    click("agents.connect", cx);
    let given = Grant::new(Mode::Suggest, Reach::default());
    assert_eq!(grant(), Some(given));
    let settings = fs::read_to_string(&file).unwrap();
    assert!(settings.contains("\"cursor\""), "{settings}");
    click("agents.done", cx);

    click("agents.cursor", cx);
    click("agents.disconnect", cx);
    click("agents.disconnect-now", cx);
    assert_eq!(grant(), None);
    let settings = fs::read_to_string(&file).unwrap();
    assert!(!settings.contains("pitaya"), "{settings}");
}

#[cfg(unix)]
#[gpui::test]
fn codex_and_claude_code_connect_through_the_command(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt;

    let agent = Agent::new(cx);
    agent.refresh(cx);
    let home = tempfile::tempdir().unwrap();
    fs::create_dir(home.path().join(".codex")).unwrap();
    fs::create_dir(home.path().join("bin")).unwrap();
    let cli = home.path().join("bin/pitaya");
    fs::write(&cli, "#!/bin/sh\necho 'pitaya recall remember'\n").unwrap();
    fs::set_permissions(&cli, fs::Permissions::from_mode(0o755)).unwrap();
    let claude = home.path().join("bin/claude");
    fs::write(&claude, "#!/bin/sh\nexit 0\n").unwrap();
    fs::set_permissions(&claude, fs::Permissions::from_mode(0o755)).unwrap();
    let places = Places {
        home: home.path().to_owned(),
        programs: vec![home.path().join("bin")],
        codex: home.path().join(".codex"),
        claude_code: home.path().join(".claude.json"),
        ..Places::default()
    };
    cx.update(|cx| {
        let program = AgentProgram::this_app(None).unwrap();
        cx.set_global(program.with_places(places));
        open_settings(Some("agents"), cx);
    });
    cx.run_until_parked();
    let cx = &mut settings_window(cx);

    click("agents.codex", cx);
    click("agents.setup", cx);
    click("agents.connect", cx);
    let skill = home.path().join(".agents/skills/pitaya/SKILL.md");
    let text = fs::read_to_string(&skill).unwrap();
    assert!(text.contains("--agent codex"), "{text}");
    assert!(home.path().join(".codex/rules/pitaya.rules").is_file());
    click("agents.done", cx);

    click("agents.codex", cx);
    click("agents.disconnect", cx);
    click("agents.disconnect-now", cx);
    assert!(!skill.exists());
    assert!(!home.path().join(".codex/rules/pitaya.rules").exists());

    click("agents.add", cx);
    click("agents.add-claude-code", cx);
    click("agents.continue", cx);
    click("agents.lock", cx);
    click("agents.connect", cx);
    let skill = home.path().join(".claude/skills/pitaya/SKILL.md");
    let settings_path = home.path().join(".claude/settings.json");
    let settings = wait_for(&settings_path, "Read(", cx);
    let text = fs::read_to_string(&skill).unwrap();
    assert!(text.contains("--agent claude-code"), "{text}");
    assert!(settings.contains("Bash("), "{settings}");
    click("agents.done", cx);

    click("agents.claude-code", cx);
    click("agents.disconnect", cx);
    click("agents.disconnect-now", cx);
    assert!(!skill.exists());
    let settings = fs::read_to_string(home.path().join(".claude/settings.json")).unwrap();
    assert!(!settings.contains("Bash("), "{settings}");
    assert!(!settings.contains("Read("), "{settings}");
}

#[gpui::test]
fn the_folders_of_pip_are_given_and_taken_back_in_the_settings(cx: &mut TestAppContext) {
    let agent = Agent::new(cx);
    agent.refresh(cx);
    let open = agent.window.vault(cx);
    let vault = open.read_with(cx, |open, _| open.vault().clone());
    cx.update(|cx| open_settings(Some("agents"), cx));
    cx.run_until_parked();
    let cx = &mut settings_window(cx);
    let pip = AgentId::parse("pip").unwrap();
    let reach = || {
        let settings = Settings::read(vault.location()).unwrap();
        settings.agents().get(&pip).map(Grant::reach)
    };
    assert_eq!(reach(), None);
    click("agents.pip", cx);
    click("agents.save", cx);
    assert_eq!(reach(), Some(Reach::default()));
    click("agents.pip", cx);
    click("agents.all-folders", cx);
    click("agents.save", cx);
    assert_eq!(reach(), Some(Reach::All));
    click("agents.pip", cx);
    click("agents.all-folders", cx);
    click("agents.folder-Work", cx);
    click("agents.save", cx);
    let work = Reach::These(vec![vault_path("Work")]);
    assert_eq!(reach(), Some(work));
    click("agents.pip", cx);
    click("agents.pip-off", cx);
    assert_eq!(reach(), None);
}

#[gpui::test]
fn turning_ai_off_takes_out_only_what_pitaya_wrote_and_says_what_is_left(cx: &mut TestAppContext) {
    let agent = Agent::new(cx);
    let open = agent.window.vault(cx);
    let vault = open.read_with(cx, |open, _| open.vault().clone());
    let home = tempfile::tempdir().unwrap();
    fs::create_dir(home.path().join(".cursor")).unwrap();
    let file = home.path().join(".cursor/mcp.json");
    let own = "{\n  \"mcpServers\": {\n    \"mine\": { \"command\": \"x\" }\n  }\n}\n";
    fs::write(&file, own).unwrap();
    let places = Places {
        home: home.path().to_owned(),
        ..Places::default()
    };
    connect(&vault, &AgentId::parse("other").unwrap(), &Grant::default()).unwrap();
    agent.refresh(cx);
    cx.update(|cx| {
        let program = AgentProgram::this_app(None).unwrap();
        cx.set_global(program.with_places(places));
        open_settings(Some("agents"), cx);
    });
    cx.run_until_parked();
    let cx = &mut settings_window(cx);
    click("agents.add", cx);
    click("agents.add-cursor", cx);
    click("agents.continue", cx);
    click("agents.connect", cx);
    click("agents.done", cx);
    let connected = fs::read_to_string(&file).unwrap();
    assert!(connected.contains("pitaya"), "{connected}");

    press("agents.on-switch", cx);
    press("agents.on-switch", cx);
    click("agents.off-cancel", cx);
    assert!(cx.debug_bounds("agents.off-remove").is_none());
    click("agents.on-switch", cx);
    assert_eq!(fs::read_to_string(&file).unwrap(), connected);
    assert!(Settings::read(vault.location()).unwrap().is_on());
    press("agents.off-remove", cx);
    assert_eq!(fs::read_to_string(&file).unwrap(), connected);
    cx.update(|window, _| window.remove_window());
    cx.run_until_parked();
    assert_eq!(fs::read_to_string(&file).unwrap(), own);
    let settings = Settings::read(vault.location()).unwrap();
    assert!(!settings.is_on());
    let id = AgentId::parse("cursor").unwrap();
    assert!(!settings.agents().contains_key(&id));
    let memory = cx.cx.update(|cx| AgentMemory::of(&open, cx));
    let left = memory.read_with(cx, |memory, _| memory.left().cloned());
    assert!(left.unwrap().contains("Another Agent"));
}

fn folders_of_codex(window: &TestWindow) -> Vec<String> {
    let settings = Settings::read(window.folder.path()).unwrap();
    let id = AgentId::parse("codex").unwrap();
    let folders = settings.agents()[&id].named().iter();
    folders.map(ToString::to_string).collect()
}

#[gpui::test]
fn the_folders_of_an_agent_follow_a_rename_and_end_when_they_are_gone(cx: &mut TestAppContext) {
    let agent = Agent::new(cx);
    agent.refresh(cx);
    let open = agent.window.vault(cx);
    let vault = open.read_with(cx, |open, _| open.vault().clone());
    turn_off(&vault).unwrap();
    for (from, to) in [("Work", "Job"), ("Job", "Craft")] {
        vault.rename(&vault_path(from), &vault_path(to)).unwrap();
    }
    cx.run_until_parked();
    assert_eq!(folders_of_codex(&agent.window), ["Craft"]);

    let secret = agent.window.folder.path().join(".secret");
    fs::create_dir(&secret).unwrap();
    vault.show_hidden_files(true).unwrap();
    let grant = Grant::new(
        Mode::Suggest,
        Reach::These(vec![vault_path(".secret"), vault_path("Craft")]),
    );
    connect(&vault, &AgentId::parse("codex").unwrap(), &grant).unwrap();
    vault.show_hidden_files(false).unwrap();
    cx.run_until_parked();
    assert_eq!(folders_of_codex(&agent.window), [".secret", "Craft"]);

    fs::remove_dir_all(agent.window.folder.path().join("Craft")).unwrap();
    agent.window.rescan(cx);
    cx.run_until_parked();
    assert_eq!(folders_of_codex(&agent.window), [".secret"]);
    let memory = cx.update(|cx| AgentMemory::of(&open, cx));
    let lost = memory.read_with(cx, |memory, _| memory.lost());
    assert!(lost.unwrap().contains("Craft"));
}

/// The folders of Codex after a start without one of them.
fn folders_after_start(sync: Option<&str>, cx: &mut TestAppContext) -> Vec<String> {
    let folder = tempfile::tempdir().unwrap();
    test_window::write(folder.path(), "Work/Plan.md", PLAN);
    if let Some(sync) = sync {
        test_window::write(folder.path(), ".pitaya/sync.json", sync);
    }
    let (vault, events) = Vault::open(folder.path()).unwrap();
    turn_on(&vault).unwrap();
    let grant = Grant::new(
        Mode::Suggest,
        Reach::These(vec![vault_path("Gone"), vault_path("Work")]),
    );
    connect(&vault, &AgentId::parse("codex").unwrap(), &grant).unwrap();
    drop((vault, events));
    let window = TestWindow::open(folder, init, cx);
    let open = window.vault(cx);
    cx.update(|cx| AgentMemory::of(&open, cx));
    cx.run_until_parked();
    folders_of_codex(&window)
}

#[gpui::test]
fn a_folder_that_went_away_while_the_app_was_closed_ends(cx: &mut TestAppContext) {
    assert_eq!(folders_after_start(None, cx), ["Work"]);
}

#[gpui::test]
fn a_missing_folder_stays_while_sync_may_still_bring_it(cx: &mut TestAppContext) {
    let linked = r#"{ "config": { "remoteVaultId": "v1", "enabled": false } }"#;
    assert_eq!(folders_after_start(Some(linked), cx), ["Gone", "Work"]);
}
