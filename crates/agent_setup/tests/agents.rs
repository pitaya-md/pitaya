#![allow(clippy::unwrap_used)]

use std::{fs, path::Path};

use agent_setup::{AGENTS, Agent, Link, Places, Plan, Server, SetupError};
use pretty_assertions::assert_eq;
use tempfile::TempDir;

const NAME: &str = "pitaya-notes-1a2b3c4d";

fn places(home: &Path) -> Places {
    Places {
        home: home.to_owned(),
        settings: home.join("settings"),
        programs: vec![home.join("bin")],
        codex: home.join(".codex"),
        claude_code: home.join(".claude.json"),
    }
}

fn server(vault: &str) -> Server {
    Server {
        name: NAME.to_owned(),
        command: "/opt/pitaya".to_owned(),
        arguments: ["mcp", "--vault", vault].map(str::to_owned).to_vec(),
    }
}

fn agent(id: &str) -> &'static Agent {
    AGENTS.iter().find(|agent| agent.id == id).unwrap()
}

fn write(home: &TempDir, path: &str, text: &str) {
    let path = home.path().join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

#[test]
fn a_settings_file_gets_the_server_and_loses_only_that() {
    for (id, path, text) in [
        ("codex", ".codex/config.toml", "model = \"x\" # mine\n"),
        ("cursor", ".cursor/mcp.json", "{\n  \"mcpServers\": {}\n}\n"),
        (
            "vs-code",
            "settings/Code/User/mcp.json",
            "{\n  \"servers\": {\n    \"a\": {}\n  }\n}\n",
        ),
    ] {
        let home = tempfile::tempdir().unwrap();
        let places = places(home.path());
        let agent = agent(id);
        assert!(!agent.is_here(&places));
        write(&home, path, text);
        assert!(agent.is_here(&places));
        let file = || fs::read_to_string(home.path().join(path)).unwrap();

        let plan = agent.add(&server("/notes"), &places).unwrap();
        assert_eq!(file(), text);
        plan.apply().unwrap();
        assert!(file().contains(NAME));
        assert_eq!(
            agent.add(&server("/notes"), &places).unwrap(),
            Plan::Nothing
        );

        agent.remove(NAME, &places).unwrap().apply().unwrap();
        assert!(!file().contains("pitaya"));
        assert_eq!(agent.remove(NAME, &places).unwrap(), Plan::Nothing);
    }
}

#[test]
fn a_file_that_changed_after_the_person_saw_the_plan_is_left_alone() {
    let home = tempfile::tempdir().unwrap();
    let places = places(home.path());
    let cursor = agent("cursor");
    fs::create_dir(home.path().join(".cursor")).unwrap();
    let plan = cursor.add(&server("/notes"), &places).unwrap();
    write(&home, ".cursor/mcp.json", "{}");
    assert!(matches!(plan.apply(), Err(SetupError::Changed(_))));

    let plan = cursor.add(&server("/notes"), &places).unwrap();
    write(&home, ".cursor/mcp.json", "{ \"mcpServers\": {} }");
    assert!(matches!(plan.apply(), Err(SetupError::Changed(_))));
    let text = fs::read_to_string(home.path().join(".cursor/mcp.json")).unwrap();
    assert_eq!(text, "{ \"mcpServers\": {} }");
}

#[test]
fn a_file_with_comments_is_refused() {
    let home = tempfile::tempdir().unwrap();
    write(&home, ".cursor/mcp.json", "{ // mine\n}");
    let refused = agent("cursor").add(&server("/notes"), &places(home.path()));
    assert!(matches!(refused, Err(SetupError::Unreadable(_))));
}

#[cfg(unix)]
#[test]
fn a_file_keeps_its_permissions_and_its_link() {
    use std::os::unix::fs::{PermissionsExt, symlink};

    let home = tempfile::tempdir().unwrap();
    write(&home, "dotfiles/mcp.json", "{}");
    let real = home.path().join("dotfiles/mcp.json");
    fs::set_permissions(&real, fs::Permissions::from_mode(0o640)).unwrap();
    fs::create_dir(home.path().join(".cursor")).unwrap();
    let link = home.path().join(".cursor/mcp.json");
    symlink(&real, &link).unwrap();
    let plan = agent("cursor").add(&server("/notes"), &places(home.path()));
    plan.unwrap().apply().unwrap();
    assert!(link.is_symlink());
    assert!(fs::read_to_string(&real).unwrap().contains(NAME));
    assert_eq!(real.metadata().unwrap().permissions().mode() & 0o777, 0o640);
}

/// A script stands in for the agent and writes down how it was called.
#[cfg(unix)]
#[test]
fn claude_code_changes_its_own_settings() {
    use std::os::unix::fs::PermissionsExt;

    let home = tempfile::tempdir().unwrap();
    let places = places(home.path());
    let claude = agent("claude-code");
    assert!(matches!(
        claude.add(&server("/notes"), &places),
        Err(SetupError::ByHand)
    ));
    let calls = home.path().join("calls");
    let script = format!("#!/bin/sh\nprintf '%s|' \"$@\" >> '{}'\n", calls.display());
    write(&home, "bin/claude", &script);
    let program = home.path().join("bin/claude");
    fs::set_permissions(program, fs::Permissions::from_mode(0o755)).unwrap();

    let old = format!("{{\"mcpServers\":{{\"{NAME}\":{{\"command\":\"/old\",\"args\":[]}}}}}}");
    write(&home, ".claude.json", &old);
    let plan = claude.add(&server("/my notes"), &places).unwrap();
    assert!(!calls.exists());
    plan.apply().unwrap();
    assert_eq!(
        fs::read_to_string(&calls).unwrap(),
        format!(
            "mcp|remove|--scope|user|{NAME}|mcp|add|--scope|user|{NAME}|--|/opt/pitaya|mcp|--vault|/my notes|"
        )
    );
    assert_eq!(
        fs::read_to_string(home.path().join(".claude.json")).unwrap(),
        old
    );

    write(&home, ".claude.json", "{ not json");
    assert!(matches!(
        claude.remove(NAME, &places),
        Err(SetupError::Unreadable(_))
    ));

    write(&home, "bin/claude", "#!/bin/sh\necho no >&2\nexit 1\n");
    let failed = plan.apply().unwrap_err().to_string();
    assert_eq!(failed, "claude did not do it: no");
}

#[cfg(unix)]
#[test]
fn codex_connects_through_the_command_and_disconnect_takes_the_skill_out() {
    use std::os::unix::fs::PermissionsExt;

    let home = tempfile::tempdir().unwrap();
    let places = places(home.path());
    fs::create_dir(home.path().join(".codex")).unwrap();
    fs::create_dir(home.path().join("bin")).unwrap();
    let cli = home.path().join("bin/pitaya");
    fs::write(&cli, "#!/bin/sh\necho 'pitaya recall remember'\n").unwrap();
    fs::set_permissions(&cli, fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(places.cli().as_deref(), Some(cli.as_path()));

    let link = Link {
        agent: "codex".to_owned(),
        vault: home.path().join("Notes"),
        command: cli.clone(),
        lock: false,
        server: NAME.to_owned(),
    };
    let codex = agent("codex");
    let plan = codex.connect_cli(&link, &places).unwrap();
    plan.apply().unwrap();
    let skill = home.path().join(".agents/skills/pitaya/SKILL.md");
    let text = fs::read_to_string(&skill).unwrap();
    assert!(text.contains("--agent codex"), "{text}");
    assert!(home.path().join(".codex/rules/pitaya.rules").is_file());
    let note = fs::read_to_string(home.path().join(".codex/AGENTS.md")).unwrap();
    assert!(note.contains("Pitaya notes are reached only"), "{note}");

    let again = codex.connect_cli(&link, &places).unwrap();
    assert_eq!(again, Plan::Nothing);

    fs::remove_file(&cli).unwrap();
    let gone = Link {
        command: agent_setup::command_in_skill(codex, &places).unwrap(),
        ..link
    };
    assert_eq!(gone.command, home.path().join("bin/pitaya"));
    codex
        .disconnect_cli(&gone, &places)
        .unwrap()
        .apply()
        .unwrap();
    assert!(!skill.exists());
    assert!(!home.path().join(".codex/rules/pitaya.rules").exists());
    let note = fs::read_to_string(home.path().join(".codex/AGENTS.md")).unwrap();
    assert!(!note.contains("Pitaya notes are reached only"), "{note}");
}

#[cfg(unix)]
#[test]
fn updating_codex_writes_the_skill_and_then_removes_the_old_server() {
    let home = tempfile::tempdir().unwrap();
    let places = places(home.path());
    let cli = install_cli(home.path());
    let old = "[mcp_servers.pitaya-notes-1a2b3c4d]\ncommand = \"/opt/pitaya\"\nargs = [\"mcp\"]\n";
    write(&home, ".codex/config.toml", old);
    let link = Link {
        agent: "codex".to_owned(),
        vault: home.path().join("Notes"),
        command: cli,
        lock: false,
        server: NAME.to_owned(),
    };
    let plan = agent("codex").connect_cli(&link, &places).unwrap();
    let config = home.path().join(".codex/config.toml");
    assert_eq!(fs::read_to_string(&config).unwrap(), old);
    plan.apply().unwrap();
    assert!(home.path().join(".agents/skills/pitaya/SKILL.md").is_file());
    let config = fs::read_to_string(&config).unwrap();
    assert!(!config.contains(NAME), "{config}");
}

#[cfg(unix)]
#[test]
fn claude_code_connects_through_the_command_and_the_lock_stays_optional() {
    let home = tempfile::tempdir().unwrap();
    let places = places(home.path());
    let cli = install_cli(home.path());
    let claude_bin = home.path().join("bin/claude");
    fs::write(&claude_bin, "#!/bin/sh\nexit 0\n").unwrap();
    install_program(&claude_bin);
    let vault = home.path().join("Notes");
    let link = Link {
        agent: "claude-code".to_owned(),
        vault: vault.clone(),
        command: cli.clone(),
        lock: false,
        server: NAME.to_owned(),
    };
    let claude = agent("claude-code");
    claude.connect_cli(&link, &places).unwrap().apply().unwrap();
    let skill = fs::read_to_string(home.path().join(".claude/skills/pitaya/SKILL.md")).unwrap();
    assert!(skill.contains("--agent claude-code"), "{skill}");
    let settings = fs::read_to_string(home.path().join(".claude/settings.json")).unwrap();
    let command = cli.to_str().unwrap();
    assert!(settings.contains(&format!("Bash({command})")), "{settings}");
    assert!(!settings.contains("Read("), "{settings}");

    let locked = Link { lock: true, ..link };
    claude
        .connect_cli(&locked, &places)
        .unwrap()
        .apply()
        .unwrap();
    let settings = fs::read_to_string(home.path().join(".claude/settings.json")).unwrap();
    let vault = vault.to_str().unwrap();
    assert!(
        settings.contains(&format!("Read({vault}/**)")),
        "{settings}"
    );

    fs::write(
        home.path().join(".claude/skills/pitaya/SKILL.md"),
        "before\n",
    )
    .unwrap();
    let plan = claude.connect_cli(&locked, &places).unwrap();
    fs::write(
        home.path().join(".claude/skills/pitaya/SKILL.md"),
        "changed\n",
    )
    .unwrap();
    assert!(matches!(plan.apply(), Err(SetupError::Changed(_))));
    assert_eq!(
        fs::read_to_string(home.path().join(".claude/skills/pitaya/SKILL.md")).unwrap(),
        "changed\n"
    );

    fs::write(
        home.path().join(".claude/skills/pitaya/SKILL.md"),
        agent_setup::skill_text_for(command, "claude-code", vault),
    )
    .unwrap();
    claude
        .disconnect_cli(&locked, &places)
        .unwrap()
        .apply()
        .unwrap();
    assert!(!home.path().join(".claude/skills/pitaya/SKILL.md").exists());
    let settings = fs::read_to_string(home.path().join(".claude/settings.json")).unwrap();
    assert!(!settings.contains("Bash("), "{settings}");
    assert!(!settings.contains("Read("), "{settings}");
}

#[cfg(unix)]
#[test]
fn the_desktop_app_is_not_taken_for_the_command() {
    let home = tempfile::tempdir().unwrap();
    let places = places(home.path());
    fs::create_dir(home.path().join("bin")).unwrap();
    let app = home.path().join("bin/pitaya");
    fs::write(
        &app,
        "#!/bin/sh\necho 'Pitaya, a workspace for Markdown notes'\n",
    )
    .unwrap();
    install_program(&app);
    assert!(places.cli().is_none());
}

#[cfg(unix)]
fn install_cli(home: &Path) -> std::path::PathBuf {
    fs::create_dir_all(home.join("bin")).unwrap();
    fs::create_dir_all(home.join(".codex")).unwrap();
    let cli = home.join("bin/pitaya");
    fs::write(&cli, "#!/bin/sh\necho 'pitaya recall remember'\n").unwrap();
    install_program(&cli);
    cli
}

#[cfg(unix)]
fn install_program(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

#[test]
fn connect_refuses_when_the_command_is_missing() {
    let home = tempfile::tempdir().unwrap();
    let places = places(home.path());
    fs::create_dir(home.path().join(".codex")).unwrap();
    assert!(places.cli().is_none());
    let link = Link {
        agent: "codex".to_owned(),
        vault: home.path().join("Notes"),
        command: home.path().join("bin/pitaya"),
        lock: false,
        server: NAME.to_owned(),
    };
    assert!(matches!(
        agent("codex").connect_cli(&link, &places),
        Err(SetupError::NoCli)
    ));
}
