use std::sync::Arc;

use pretty_assertions::assert_eq;
use sync::{SyncPath, VaultId, wire::EncryptionMode};
use sync_client::{
    AgentChange, AgentFolders, AgentGrant, AgentLine, AgentMode, AgentRun, Client,
    CreatedAgentAccess, Error, NewVault, RunStart, VaultFiles, VaultKeyAccess,
};
use sync_test_server::Rules;

use crate::setup::{Setup, new_vault};

fn grant() -> AgentGrant {
    AgentGrant {
        name: "Cloud agent".to_owned(),
        mode: AgentMode::Read,
        folders: AgentFolders::These(vec!["Projects/".to_owned()]),
        memory_folder: "Memory/".to_owned(),
    }
}

fn let_in(client: &Client, vault: &VaultId) -> Result<CreatedAgentAccess, Error> {
    let VaultKeyAccess::Open(vault_key) = client.vault_key(vault)? else {
        panic!("the vault is closed");
    };
    client.create_agent_access(vault, &grant(), &vault_key)
}

#[test]
fn an_agent_gets_access_to_a_private_vault_and_to_one_that_the_server_opens() {
    let setup = Setup::new();
    let (owner, _) = setup.registered();
    let (private, _) = new_vault(&owner);
    let managed = VaultId::new("managed");
    owner
        .create_vault(&NewVault {
            id: &managed,
            name: "Notes",
            encryption_mode: EncryptionMode::Managed,
            team: None,
        })
        .unwrap();
    for vault in [&private, &managed] {
        let created = let_in(&owner, vault).unwrap();
        assert_eq!(created.access.grant, grant());
        let start = format!(
            "pitaya-agent-v1 https://sync.invalid {} ",
            created.access.id
        );
        assert!(created.line.starts_with(&start));
    }
}

#[test]
fn a_server_without_agents_says_so() {
    let setup = Setup::new();
    let (owner, _) = setup.registered();
    let (vault, _) = new_vault(&owner);
    setup.server.set_rules(Rules {
        has_agents: false,
        ..Rules::default()
    });
    assert!(matches!(let_in(&owner, &vault), Err(Error::NoAgentAccess)));
}

#[test]
fn an_access_changes_without_another_line() {
    let setup = Setup::new();
    let (owner, _) = setup.registered();
    let (vault, _) = new_vault(&owner);
    assert!(owner.capabilities().unwrap().agent_editing);
    let id = let_in(&owner, &vault).unwrap().access.id;
    let used_at = "2026-12-31T00:00:00Z";
    setup.server.use_agent_access(&id, used_at);
    let wider = AgentGrant {
        mode: AgentMode::Edit,
        folders: AgentFolders::All,
        ..grant()
    };
    let renamed = AgentChange {
        name: Some("Helper".to_owned()),
        ..AgentChange::default()
    };
    owner.change_agent_access(&vault, &id, &renamed).unwrap();
    let change = AgentChange::between(&grant(), &wider);
    let changed = owner.change_agent_access(&vault, &id, &change).unwrap();
    let wider = AgentGrant {
        name: "Helper".to_owned(),
        ..wider
    };
    assert_eq!((&changed.id, &changed.grant), (&id, &wider));
    let known = owner.agent_accesses(&vault).unwrap();
    assert_eq!(known, [changed]);
    assert_eq!(known[0].last_used_at, Some(used_at.parse().unwrap()));
    owner.delete_agent_access(&vault, &id).unwrap();
    assert_eq!(owner.agent_accesses(&vault).unwrap(), []);
    let gone = owner.change_agent_access(&vault, &id, &change);
    assert!(matches!(gone, Err(Error::NotFound)));
}

#[test]
fn an_access_with_a_mode_from_a_later_server_is_listed_and_can_end() {
    let setup = Setup::new();
    let (owner, _) = setup.registered();
    let (vault, _) = new_vault(&owner);
    let id = let_in(&owner, &vault).unwrap().access.id;
    setup.server.set_agent_mode(&id, "publish");
    let known = owner.agent_accesses(&vault).unwrap();
    assert_eq!(known[0].grant.mode, AgentMode::Unknown);
    let change = AgentChange::between(&grant(), &known[0].grant);
    owner.change_agent_access(&vault, &id, &change).unwrap_err();
    owner.delete_agent_access(&vault, &id).unwrap();
    assert_eq!(owner.agent_accesses(&vault).unwrap(), []);
}

#[test]
fn an_agent_works_with_its_line_until_its_access_ends() {
    let setup = Setup::new();
    let (owner, _) = setup.registered();
    let (private, _) = new_vault(&owner);
    let managed = VaultId::new("managed");
    owner
        .create_vault(&NewVault {
            id: &managed,
            name: "Notes",
            encryption_mode: EncryptionMode::Managed,
            team: None,
        })
        .unwrap();
    let note: SyncPath = "Projects/Plan.md".parse().unwrap();
    let moved: SyncPath = "Projects/Old plan.md".parse().unwrap();
    for vault in [&private, &managed] {
        let created = let_in(&owner, vault).unwrap();
        let line: AgentLine = created.line.parse().unwrap();
        let session = line
            .open(Arc::new(setup.server.clone()), setup.clock.clone())
            .unwrap();
        assert_eq!(session.reach.mode, AgentMode::Read);
        assert_eq!(session.reach.folders, grant().folders);
        assert_eq!(session.reach.memory_folder, "Memory/");

        let files = session.files;
        files.upload(&note, b"one", Some(0)).unwrap();
        setup.server.expire_access_tokens();
        assert_eq!(files.download(&note, None).unwrap().bytes, b"one");
        let wrong = files.rename(&note, &moved, Some(7));
        assert!(matches!(wrong, Err(Error::VersionConflict)));
        files.rename(&note, &moved, Some(1)).unwrap();

        owner
            .delete_agent_access(vault, &created.access.id)
            .unwrap();
        setup.server.expire_access_tokens();
        assert!(matches!(files.list(), Err(Error::SignedOut)));
        let again = line.open(Arc::new(setup.server.clone()), setup.clock.clone());
        assert!(matches!(again.map(drop), Err(Error::SignedOut)));
    }
}

#[test]
fn a_line_that_is_not_complete_opens_nothing() {
    let setup = Setup::new();
    let (owner, _) = setup.registered();
    let (vault, _) = new_vault(&owner);
    let line = let_in(&owner, &vault).unwrap().line;
    assert!(line.parse::<AgentLine>().is_ok());
    let parts: Vec<_> = line.split(' ').collect();
    for without in 0..parts.len() {
        let mut fewer = parts.clone();
        fewer.remove(without);
        assert!(fewer.join(" ").parse::<AgentLine>().is_err());
    }
    let shown = format!("{:?}", line.parse::<AgentLine>().unwrap());
    assert!(!shown.contains(parts[3]) && !shown.contains(parts[4]));
}

#[test]
fn the_changes_of_an_agent_come_apart_from_those_of_a_person() {
    let setup = Setup::new();
    let (owner, _) = setup.registered();
    let (vault, key) = new_vault(&owner);
    let person = VaultFiles::new(owner.clone(), vault.clone(), key);
    let created = let_in(&owner, &vault).unwrap();
    let line: AgentLine = created.line.parse().unwrap();
    let session = line.open(Arc::new(setup.server.clone()), setup.clock);
    let agent = session.unwrap().files;
    let plan: SyncPath = "Projects/Plan.md".parse().unwrap();
    let new: SyncPath = "Projects/New.md".parse().unwrap();
    person.upload(&plan, b"1", Some(0)).unwrap();
    agent.upload(&plan, b"2", Some(1)).unwrap();
    agent.upload(&plan, b"3", Some(2)).unwrap();
    person.upload(&plan, b"4", Some(3)).unwrap();
    agent.upload(&plan, b"5", Some(4)).unwrap();
    agent.upload(&new, b"1", Some(0)).unwrap();

    owner
        .delete_agent_access(&vault, &created.access.id)
        .unwrap();
    let changes = owner.agent_changes(&vault, &created.access.id).unwrap();
    let runs: Vec<_> = changes
        .iter()
        .map(|note| (note.path.clone(), note.runs.clone()))
        .collect();
    let run = |start, last_version| AgentRun {
        start,
        last_version,
    };
    assert_eq!(
        runs,
        [
            (
                plan,
                vec![run(RunStart::After(4), 5), run(RunStart::After(1), 3)]
            ),
            (new, vec![run(RunStart::Created, 1)]),
        ]
    );
}
