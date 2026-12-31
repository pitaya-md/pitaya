use pretty_assertions::assert_eq;
use sync::{
    Role, VaultId,
    wire::{EncryptionMode, Plan, Quota, TeamRole, TeamVault},
};
use sync_client::{
    Error, NewTeamInvite, NewVault, TeamInviteKey, VaultFiles, VaultGrant, VaultKeyAccess,
};
use sync_test_server::{PlanLimits, Rules};

use crate::setup::{EMAIL, PASSWORD, Setup, password};

const EVE: &str = "eve@example.org";

#[test]
fn a_person_joins_a_team_and_its_vaults_go_to_the_owner_when_they_leave() {
    let setup = Setup::new();
    let (owner, _) = setup.registered();
    let member = setup.device();
    member.register(EVE, &password(PASSWORD), "Eve").unwrap();
    let eve = member.profile().unwrap().id;
    let team = owner.create_team("Kitchen").unwrap();
    assert_eq!(team.role, TeamRole::Owner);

    let menu = VaultId::new("menu");
    let vault = NewVault {
        id: &menu,
        name: "Menu",
        encryption_mode: EncryptionMode::Managed,
        team: Some(&team.id),
    };
    owner.create_vault(&vault).unwrap();
    let invite = NewTeamInvite {
        id: "invite".to_owned(),
        email: EVE.to_owned(),
        role: TeamRole::Admin,
        vaults: vec![VaultGrant {
            vault: menu.clone(),
            role: Role::Editor,
        }],
    };
    let link = owner.invite_to_team(&team.id, &invite).unwrap().link;
    assert!(link.unwrap().expose().contains("/team-invite/"));
    assert_eq!(owner.sent_team_invites(&team.id).unwrap().items.len(), 1);
    let waiting = member.team_invites().unwrap().items.remove(0);
    assert_eq!(
        (&*waiting.team_name, &*waiting.vaults[0].name),
        ("Kitchen", "Menu")
    );
    let joined = member
        .accept_team_invite(TeamInviteKey::Id(&waiting.id))
        .unwrap();
    assert_eq!(
        (joined.id.clone(), joined.role),
        (team.id.clone(), TeamRole::Admin)
    );

    assert_eq!(member.vault(&menu).unwrap().role, Role::Editor);

    let id = VaultId::new("recipes");
    let vault = NewVault {
        id: &id,
        name: "Recipes",
        encryption_mode: EncryptionMode::Managed,
        team: Some(&team.id),
    };
    assert_eq!(
        member.create_vault(&vault).unwrap().team_id.as_ref(),
        Some(&team.id)
    );
    let seen = owner.team_vaults(&team.id).unwrap().items.remove(1);
    assert_eq!((seen.owner_id, seen.role), (eve.clone(), None));
    assert!(matches!(owner.vault(&id), Err(Error::NoAccess(_))));

    member
        .set_team_vault_role(&team.id, &menu, &eve, Role::Viewer)
        .unwrap();
    assert!(matches!(
        owner.set_team_vault_role(&team.id, &id, &eve, Role::Viewer),
        Err(Error::NoAccess(_))
    ));
    let seen = owner.team_vaults_with_members(&team.id).unwrap().items;
    let people = |vault: &TeamVault| {
        let members = vault.members.iter().flatten();
        let people = members.map(|member| (member.email.clone(), member.role, member.has_key));
        people.collect::<Vec<_>>()
    };
    assert_eq!(
        people(&seen[0]),
        [
            (EMAIL.to_owned(), Role::Owner, true),
            (EVE.to_owned(), Role::Viewer, true)
        ]
    );
    assert_eq!(people(&seen[1]), [(EVE.to_owned(), Role::Owner, true)]);
    owner.remove_from_team_vault(&team.id, &menu, &eve).unwrap();
    assert!(matches!(member.vault(&menu), Err(Error::NoAccess(_))));
    assert_eq!(member.teams().unwrap().items.len(), 1);

    member.remove_team_member(&team.id, &eve).unwrap();
    assert!(member.teams().unwrap().items.is_empty());
    assert!(matches!(member.vault(&menu), Err(Error::NoAccess(_))));
    assert_eq!(owner.vault(&id).unwrap().role, Role::Owner);
    assert!(matches!(
        owner.vault_key(&id).unwrap(),
        VaultKeyAccess::Open(_)
    ));
}

#[test]
fn a_full_plan_names_what_is_full() {
    let setup = Setup::new();
    let (owner, _) = setup.registered();
    assert_eq!(owner.usage().unwrap(), None);
    setup.server.set_rules(Rules {
        plan_limits: Some(PlanLimits {
            bytes: 200,
            vaults: 1,
            devices: 1,
        }),
        ..Rules::default()
    });
    let id = VaultId::new("notes");
    let mut vault = NewVault {
        id: &id,
        name: "Notes",
        encryption_mode: EncryptionMode::EndToEnd,
        team: None,
    };
    owner.create_vault(&vault).unwrap();
    let files = VaultFiles::new(
        owner.clone(),
        id.clone(),
        owner.create_vault_key(&id).unwrap(),
    );
    let note = "note.md".parse().unwrap();
    files.upload(&note, b"text", None).unwrap();
    assert!(matches!(
        files.upload(&note, &[7; 300], None),
        Err(Error::VaultFull)
    ));

    let other = VaultId::new("other");
    vault.id = &other;
    assert!(matches!(
        owner.create_vault(&vault),
        Err(Error::TooManyVaults)
    ));
    let second = setup
        .device()
        .sign_in(crate::setup::EMAIL, &password(PASSWORD));
    assert!(matches!(second, Err(Error::TooManyDevices)));

    let usage = owner.usage().unwrap().unwrap();
    let one = Quota {
        used: 1,
        limit: Some(1),
    };
    assert_eq!(
        (usage.plan, usage.vaults, usage.devices),
        (Plan::Free, one, one)
    );
    assert!(usage.vaults.is_reached() && !usage.bytes.is_reached());
}
