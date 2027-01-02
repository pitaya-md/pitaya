use gpui::{App, SharedString, Task, Window};
use language::tr;
use sync::{UserId, wire::TeamMember};
use sync_ui::form::{confirm, space};

use crate::{Details, name_of, open_team::is_private, quoted, vault_name};

/// What happens to the vaults of someone who goes out of a team.
#[derive(Debug, Default, PartialEq, Eq)]
struct Heritage {
    /// The vaults that the owner of the team gets.
    vaults: Vec<SharedString>,
    bytes: u64,
    /// Those that the owner cannot open yet, because someone who has the key has to share it.
    waiting: Vec<SharedString>,
    /// Those that nobody else can open.
    lost: Vec<SharedString>,
}

impl Heritage {
    fn of(member: &UserId, details: &Details) -> Self {
        let mut heritage = Self::default();
        let owned = details.vaults.iter();
        for vault in owned.filter(|vault| vault.owner_id == *member) {
            let name = vault_name(&vault.name);
            heritage.vaults.push(name.clone());
            heritage.bytes += vault.storage_used_bytes;
            let Some(people) = vault.members.as_ref().filter(|_| is_private(vault)) else {
                continue;
            };
            let mut with_key = people
                .iter()
                .filter(|person| person.has_key && person.user_id != *member)
                .peekable();
            if with_key.peek().is_none() {
                heritage.lost.push(name);
            } else if !with_key.any(|person| person.user_id == details.team.owner_id) {
                heritage.waiting.push(name);
            }
        }
        heritage
    }
}

/// Asks whether someone goes out of the team, and names what that does to the vaults.
pub(crate) fn confirm_removal(
    member: &TeamMember,
    own: &UserId,
    details: &Details,
    window: &mut Window,
    cx: &mut App,
) -> Task<bool> {
    let (name, team) = (name_of(member), &details.team.name);
    let is_own = member.user_id == *own;
    let message = message(member, own, details);
    let (title, action) = match is_own {
        true => (tr!("Leave “{team}”?"), tr!("Leave Team")),
        false => (tr!("Remove {name} from “{team}”?"), tr!("Remove from Team")),
    };
    confirm(title, message, action.as_str(), window, cx)
}

fn message(member: &TeamMember, own: &UserId, details: &Details) -> String {
    let is_own = member.user_id == *own;
    let is_heir = details.team.owner_id == *own;
    let heir = details.owner_name();
    let name = name_of(member);
    let heritage = Heritage::of(&member.user_id, details);
    let mut parts = vec![match is_own {
        true => {
            tr!("You go out of all its vaults at once. What is on this computer stays here.").into()
        }
        false => tr!(
            "{name} goes out of all its vaults at once. What is on their computers stays there."
        ),
    }];
    if !heritage.vaults.is_empty() {
        let vaults = quoted(heritage.vaults);
        parts.push(match is_heir {
            true if details.server.plans && heritage.bytes > 0 => {
                let size = space(heritage.bytes);
                tr!("You become the owner of {vaults}, which takes {size} of your space.")
            }
            true => tr!("You become the owner of {vaults}."),
            false => tr!("{heir} becomes the owner of {vaults}."),
        });
    }
    if !heritage.waiting.is_empty() {
        let vaults = quoted(heritage.waiting);
        parts.push(match is_heir {
            true => tr!("For you, {vaults} opens only once someone who has access uses Pitaya."),
            false => {
                tr!("For {heir}, {vaults} opens only once someone who has access uses Pitaya.")
            }
        });
    }
    if !heritage.lost.is_empty() {
        let vaults = quoted(heritage.lost);
        parts.push(match (is_own, is_heir) {
            (true, _) => tr!(
                "Nobody but you can open {vaults}. First give {heir} access and wait until it \
                 opens, or its notes on the server are lost."
            ),
            (false, true) => tr!(
                "Nobody but {name} can open {vaults}. First give yourself access and wait until \
                 it opens, or its notes on the server are lost."
            ),
            (false, false) => tr!(
                "Nobody but {name} can open {vaults}. First give {heir} access and wait until it \
                 opens, or its notes on the server are lost."
            ),
        });
    }
    parts.join("\n\n")
}
