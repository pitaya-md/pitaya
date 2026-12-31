use gpui::{App, Entity};
use properties::{Authors, Person};
use property_ui::VaultProperties;
use sync_ui::{AccountState, VaultSync, member_name};
use workspace::{AppStore, OpenVault, Workspace};

/// Tells the properties of every vault who can be the author of a note there.
pub(crate) fn init(cx: &mut App) {
    cx.observe_new::<Workspace>(|workspace, _, cx| {
        let open = workspace.vault().clone();
        let sync = VaultSync::of(&open, cx);
        follow(&open, &sync, cx);
        let open = open.downgrade();
        cx.observe(&sync, move |_, sync, cx| {
            if let Some(open) = open.upgrade() {
                follow(&open, &sync, cx);
            }
        })
        .detach();
    })
    .detach();
}

fn follow(open: &Entity<OpenVault>, sync: &Entity<VaultSync>, cx: &mut App) {
    let authors = authors(sync, cx).unwrap_or_default();
    let properties = VaultProperties::of(open, cx);
    if **properties.read(cx).authors() != authors {
        properties.update(cx, |properties, cx| properties.set_authors(authors, cx));
    }
}

/// `None` while it is not known who uses the vault, so that no note gets the wrong author. Only a
/// vault that is on a server has the app look for an account. Without one, the person is this
/// computer.
fn authors(sync: &Entity<VaultSync>, cx: &mut App) -> Option<Authors> {
    let vault = sync.read(cx);
    vault.link()?;
    let mut user = None;
    if let Some(account) = vault.account().filter(|_| vault.is_linked()).cloned() {
        account.update(cx, |account, cx| account.load(cx));
        match account.read(cx).state() {
            AccountState::Unknown | AccountState::Failed(_) => return None,
            AccountState::SignedOut => {}
            AccountState::SignedIn(account) => user = Some(account.clone()),
        }
    }
    let members = sync.read(cx).members().iter();
    let mut members: Vec<_> = members
        .map(|member| Person {
            id: member.user_id.to_string(),
            label: member_name(member).to_owned(),
            email: Some(member.email.clone()),
            avatar_url: None,
        })
        .collect();
    let id = user.as_ref().map(|user| user.user_id.to_string());
    // A guest does not get the list of members, and without a connection nobody does.
    if let Some((user, id)) = user.zip(id.clone())
        && !members.iter().any(|member| member.id == id)
    {
        members.push(Person {
            id,
            label: user
                .display_name
                .filter(|name| !name.trim().is_empty())
                .unwrap_or_else(|| user.email.clone()),
            email: Some(user.email),
            avatar_url: None,
        });
    }
    Some(Authors {
        user: id,
        members,
        device: AppStore::device(cx),
        devices: Vec::new(),
    })
}
