use pretty_assertions::assert_eq;
use sync::{
    Access, AccessLevel, Grant, PathRule, Principal, Role, SyncPath, VaultId, VaultKey,
    leftover_comment_rules, missing_comment_rules,
};
use sync_client::{
    Client, CreatedInvite, Error, GroupChange, InviteLink, NewInvite, SettingsChange,
    VaultKeyAccess,
};

use crate::setup::{PASSWORD, Setup, new_vault, password};

const NOTE: &str = "Secret/Plan.md";
const COMMENTS: &str = ".pitaya/comments/Secret/Plan.md.json";

pub fn new_member(setup: &Setup, email: &str) -> Client {
    let member = setup.device();
    member.register(email, &password(PASSWORD), "Eve").unwrap();
    member
}

pub fn invited(owner: &Client, vault: &VaultId, key: &VaultKey, email: &str) -> CreatedInvite {
    let invite = NewInvite {
        id: format!("invite of {email}"),
        email: email.to_owned(),
        role: Role::Editor,
        grants: Vec::new(),
    };
    owner.invite(vault, key, &invite).unwrap()
}

pub fn follow(member: &Client, invite: &CreatedInvite) {
    let link = invite.link.as_ref().unwrap().expose();
    let link: InviteLink = link.parse().unwrap();
    member.accept_invite_link(&link.secrets).unwrap();
}

fn level(member: &Client, vault: &VaultId, path: &str) -> AccessLevel {
    let path: SyncPath = path.parse().unwrap();
    member.overview(vault).unwrap().access.level(&path)
}

#[test]
fn the_link_of_an_invitation_opens_the_vault_and_the_server_never_sees_its_key() {
    let setup = Setup::new();
    let (owner, _) = setup.registered();
    let (vault, key) = new_vault(&owner);
    let invite = invited(&owner, &vault, &key, "eve@example.org");
    let pending = owner.overview(&vault).unwrap().invites.items;
    assert_eq!(pending[0].email, "eve@example.org");

    let member = new_member(&setup, "eve@example.org");
    follow(&member, &invite);
    assert!(matches!(
        member.vault_key(&vault).unwrap(),
        VaultKeyAccess::Open(opened) if opened == key
    ));
    let link = invite.link.unwrap();
    let link_key = link.expose().split_once("#k=").unwrap().1;
    assert!(!setup.server.has_seen(link_key));
}

#[test]
fn a_closed_folder_closes_its_comments_too() {
    let setup = Setup::new();
    let (owner, signed_in) = setup.registered();
    let (vault, key) = new_vault(&owner);
    let member = new_member(&setup, "eve@example.org");
    follow(&member, &invited(&owner, &vault, &key, "eve@example.org"));
    assert_eq!(level(&member, &vault, COMMENTS), AccessLevel::Edit);

    owner
        .change_path_rule(&vault, "Secret/", |rule| rule.restricted = true)
        .unwrap();
    let access = member.overview(&vault).unwrap().access;
    let Access::Limited { rules, .. } = access else {
        panic!("a member has full access");
    };
    let closed: Vec<_> = rules
        .iter()
        .map(|rule| (rule.path.as_str(), rule.level))
        .collect();
    assert_eq!(
        closed,
        [
            ("Secret/", AccessLevel::None),
            (".pitaya/comments/Secret/", AccessLevel::None)
        ]
    );

    let group = owner.create_group(&vault, "Board", &[]).unwrap();
    let board = Principal::Group(group.id.clone());
    owner
        .change_path_rule(&vault, "Secret/", |rule| {
            rule.set(&board, Some(AccessLevel::View));
        })
        .unwrap();
    assert_eq!(level(&member, &vault, NOTE), AccessLevel::None);
    let people = owner.overview(&vault).unwrap().members.items;
    let eve = people
        .into_iter()
        .find(|member| member.user_id != signed_in.account.user_id)
        .unwrap();
    let change = GroupChange {
        member_ids: Some(vec![eve.user_id]),
        ..GroupChange::default()
    };
    owner.change_group(&vault, &group.id, &change).unwrap();
    assert_eq!(level(&member, &vault, NOTE), AccessLevel::View);
    assert_eq!(level(&member, &vault, COMMENTS), AccessLevel::View);

    let rules = owner.overview(&vault).unwrap().rules;
    assert_eq!(missing_comment_rules(&rules), []);
    owner
        .change_path_rule(&vault, "Secret/", |rule| *rule = PathRule::none("Secret/"))
        .unwrap();
    assert_eq!(setup.server.path_rules(&vault), []);
}

#[test]
fn a_rule_in_doubt_is_not_replaced() {
    let setup = Setup::new();
    let (owner, _) = setup.registered();
    let (vault, _) = new_vault(&owner);
    let mut closed = PathRule::none("Cafe\u{301}/");
    closed.restricted = true;
    owner.put_rule(&vault, &closed).unwrap();
    let changed = owner.change_path_rule(&vault, "Caf\u{e9}/", |rule| {
        rule.set(
            &Principal::Group("board".to_owned()),
            Some(AccessLevel::View),
        );
    });
    assert!(matches!(changed, Err(Error::UnclearRule(_))));
    assert_eq!(setup.server.path_rules(&vault), [closed]);
}

#[test]
fn a_repair_leaves_alone_what_someone_else_is_closing() {
    let setup = Setup::new();
    let (owner, _) = setup.registered();
    let (vault, _) = new_vault(&owner);
    let closed = |path: &str| {
        let mut rule = PathRule::none(path);
        rule.restricted = true;
        rule
    };
    owner.put_rule(&vault, &closed("Old/")).unwrap();
    let seen = missing_comment_rules(&owner.overview(&vault).unwrap().rules);
    let closing = closed("Secret/").for_comments();
    owner.put_rule(&vault, &closing).unwrap();
    owner.repair_comment_rules(&vault, &seen).unwrap();
    let rules = setup.server.path_rules(&vault);
    assert_eq!(
        rules,
        [closed("Old/"), closing, closed("Old/").for_comments()]
    );
}

#[test]
fn a_repair_never_opens_the_comments_of_a_note_without_a_rule() {
    let setup = Setup::new();
    let (owner, _) = setup.registered();
    let (vault, _) = new_vault(&owner);
    let mut leftover = PathRule::none(NOTE).for_comments();
    leftover.restricted = true;
    owner.put_rule(&vault, &leftover).unwrap();
    let rules = owner.overview(&vault).unwrap().rules;
    let seen = missing_comment_rules(&rules);
    owner.repair_comment_rules(&vault, &seen).unwrap();
    assert_eq!(setup.server.path_rules(&vault), [leftover.clone()]);

    assert_eq!(leftover_comment_rules(&rules), [leftover.clone()]);
    owner.remove_leftover_rule(&vault, &leftover).unwrap();
    assert_eq!(setup.server.path_rules(&vault), []);
}

#[test]
fn a_guest_opens_only_what_was_picked() {
    let setup = Setup::new();
    let (owner, _) = setup.registered();
    let (vault, key) = new_vault(&owner);
    let grant = Grant {
        path: NOTE.to_owned(),
        can_write: false,
    };
    let invite = NewInvite {
        id: "invite".to_owned(),
        email: "guest@example.org".to_owned(),
        role: Role::Guest,
        grants: vec![grant.for_comments(), grant],
    };
    let invite = owner.invite(&vault, &key, &invite).unwrap();
    let guest = new_member(&setup, "guest@example.org");
    follow(&guest, &invite);
    assert_eq!(level(&guest, &vault, NOTE), AccessLevel::View);
    assert_eq!(level(&guest, &vault, COMMENTS), AccessLevel::View);
    assert_eq!(level(&guest, &vault, "Other.md"), AccessLevel::None);
}

#[test]
fn only_managers_change_who_shares_a_vault() {
    let setup = Setup::new();
    let (owner, signed_in) = setup.registered();
    let (vault, key) = new_vault(&owner);
    let member = new_member(&setup, "eve@example.org");
    follow(&member, &invited(&owner, &vault, &key, "eve@example.org"));
    let everyone = SettingsChange {
        allow_guests: Some(false),
        ..SettingsChange::default()
    };
    assert!(matches!(
        member.change_vault(&vault, &everyone),
        Err(Error::NoAccess(_))
    ));
    assert!(!owner.change_vault(&vault, &everyone).unwrap().allow_guests);

    let people = owner.overview(&vault).unwrap().members.items;
    let eve = people
        .iter()
        .find(|member| member.user_id != signed_in.account.user_id)
        .unwrap();
    owner.set_role(&vault, &eve.user_id, Role::Viewer).unwrap();
    assert_eq!(level(&member, &vault, NOTE), AccessLevel::View);
    assert!(matches!(
        member.delete_vault(&vault),
        Err(Error::NoAccess(_))
    ));
    member.remove_member(&vault, &eve.user_id).unwrap();
    assert!(matches!(member.overview(&vault), Err(Error::NoAccess(_))));
    owner.delete_vault(&vault).unwrap();
    assert!(owner.vaults().unwrap().is_empty());
}
