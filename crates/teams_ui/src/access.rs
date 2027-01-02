use std::{hash::Hash, rc::Rc};

use gpui::{AnyElement, App, IntoElement, RenderOnce, SharedString, Window};
use language::tr;
use rustc_hash::FxHashMap;
use sync::{Role, TeamId, UserId, VaultId};
use sync_client::{Client, Error, Result};
use sync_ui::{ChoiceRow, form::role_name};
use ui::{ControlSize, Label, LabelSize, PopUpButton, Tone};

use crate::{code, problem};

/// The roles that someone can get in a vault.
const ROLES: [Role; 3] = [Role::Admin, Role::Editor, Role::Viewer];
pub(crate) const FIRST_ROLE: Role = Role::Editor;

/// Who gets into what, as the server has it and as the person wants it.
pub(crate) struct Draft<K> {
    saved: FxHashMap<K, Role>,
    wanted: FxHashMap<K, Role>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    Add(Role),
    Change(Role),
    Remove,
}

impl<K: Clone + Eq + Hash> Draft<K> {
    pub fn new(saved: impl IntoIterator<Item = (K, Role)>) -> Self {
        let saved: FxHashMap<_, _> = saved.into_iter().collect();
        Self {
            wanted: saved.clone(),
            saved,
        }
    }

    pub fn role(&self, key: &K) -> Option<Role> {
        self.wanted.get(key).copied()
    }

    pub fn is_saved(&self, key: &K) -> bool {
        self.saved.contains_key(key)
    }

    pub fn set(&mut self, key: K, role: Option<Role>) {
        match role {
            Some(role) => self.wanted.insert(key, role),
            None => self.wanted.remove(&key),
        };
    }

    pub fn len(&self) -> usize {
        self.wanted.len()
    }

    pub fn wanted(&self) -> impl Iterator<Item = (&K, Role)> {
        self.wanted.iter().map(|(key, role)| (key, *role))
    }

    pub fn step(&self, key: &K) -> Option<Step> {
        match (self.saved.get(key), self.wanted.get(key)) {
            (None, Some(role)) => Some(Step::Add(*role)),
            (Some(_), None) => Some(Step::Remove),
            (Some(old), Some(new)) if old != new => Some(Step::Change(*new)),
            _ => None,
        }
    }

    pub fn is_changed(&self) -> bool {
        self.saved != self.wanted
    }

    /// The server took a step.
    pub fn is_done(&mut self, key: &K) {
        match self.wanted.get(key) {
            Some(role) => self.saved.insert(key.clone(), *role),
            None => self.saved.remove(key),
        };
    }
}

/// One change of who opens a vault of a team.
pub(crate) struct Change {
    pub vault: VaultId,
    pub person: UserId,
    pub step: Step,
    /// Names the change when it does not work.
    pub about: SharedString,
}

impl Change {
    /// Someone else may have done the same meanwhile, which is no problem.
    fn make(&self, client: &Client, team: &TeamId) -> Result<()> {
        let (vault, person) = (&self.vault, &self.person);
        let is_there = |error: &Error| code(error) == Some("already_exists");
        match self.step {
            Step::Add(role) => match client.add_to_team_vault(team, vault, person, role) {
                Err(error) if is_there(&error) => {
                    client.set_team_vault_role(team, vault, person, role)
                }
                added => added,
            },
            Step::Change(role) => client.set_team_vault_role(team, vault, person, role),
            Step::Remove => match client.remove_from_team_vault(team, vault, person) {
                Err(Error::NotFound) => Ok(()),
                removed => removed,
            },
        }
    }
}

/// Makes one change after the other, up to the first that does not work. Returns how many did, and
/// why the next one did not.
pub(crate) fn make_all(
    changes: &[Change],
    client: &Client,
    team: &TeamId,
) -> (usize, Option<SharedString>) {
    for (done, change) in changes.iter().enumerate() {
        if let Err(error) = change.make(client, team) {
            let text = format!("{}: {}", change.about, problem(&error));
            return (done, Some(text.into()));
        }
    }
    (changes.len(), None)
}

type OnChange = Rc<dyn Fn(Option<Role>, &mut Window, &mut App)>;

/// Someone or something in a list, whether there is access, and as what.
#[derive(IntoElement)]
pub(crate) struct AccessRow {
    id: SharedString,
    label: SharedString,
    detail: Option<SharedString>,
    picture: AnyElement,
    role: Option<Role>,
    /// Whether the person cannot change it.
    is_locked: bool,
    on_change: OnChange,
}

impl AccessRow {
    pub fn new(
        id: impl Into<SharedString>,
        label: impl Into<SharedString>,
        picture: impl IntoElement,
        role: Option<Role>,
        on_change: impl Fn(Option<Role>, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            detail: None,
            picture: picture.into_any_element(),
            role,
            is_locked: false,
            on_change: Rc::new(on_change),
        }
    }

    pub fn detail(mut self, detail: Option<impl Into<SharedString>>) -> Self {
        self.detail = detail.map(Into::into);
        self
    }

    pub fn locked(mut self, is_locked: bool) -> Self {
        self.is_locked = is_locked;
        self
    }
}

impl RenderOnce for AccessRow {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let Self {
            id,
            label,
            detail,
            picture,
            role,
            is_locked,
            on_change,
        } = self;
        let toggle = {
            let on_change = on_change.clone();
            move |window: &mut Window, cx: &mut App| {
                let role = role.is_none().then_some(FIRST_ROLE);
                on_change(role, window, cx);
            }
        };
        let choice = role.map(|role| {
            let selected = ROLES.iter().position(|known| *known == role);
            match selected.filter(|_| !is_locked) {
                Some(selected) => PopUpButton::new(
                    format!("{id}-role"),
                    tr!("Role of {label}"),
                    ROLES.map(role_name),
                    selected,
                )
                .size(ControlSize::Small)
                .on_select(move |role, window, cx| on_change(Some(ROLES[role]), window, cx))
                .into_any_element(),
                None => Label::new(role_name(role))
                    .size(LabelSize::Small)
                    .tone(Tone::Muted)
                    .into_any_element(),
            }
        });
        ChoiceRow::new(id, label, picture, role.is_some(), toggle)
            .detail(detail)
            .locked(is_locked)
            .end(choice)
    }
}
