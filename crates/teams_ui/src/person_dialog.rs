use gpui::{
    App, AppContext, Context, DismissEvent, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, ParentElement, Render, SharedString, Styled, Subscription,
    Window, div,
};
use language::tr;
use settings_ui::open_dialog;
use sync::{
    Role, UserId, VaultId,
    wire::{TeamMember, TeamRole},
};
use sync_client::Result;
use sync_ui::{
    dialog::{self, WIDTH, body, footer, header, note, part_title, press, quiet_button, rows},
    form::button,
};
use ui::{ControlSize, Icon, IconName, Label, SegmentedControl, ThemeContext, rems_from_px};

use crate::{
    OpenTeam,
    access::{AccessRow, Change, Draft, make_all},
    leaving::confirm_removal,
    name_of,
    open_team::is_private,
    problem, vault_name,
};

const TEAM_ROLES: [TeamRole; 2] = [TeamRole::Admin, TeamRole::Member];

/// What someone may do in a team, and which of its vaults they open. For those who manage the team.
pub struct PersonDialog {
    team: Entity<OpenTeam>,
    member: TeamMember,
    /// The role in the team that the person chose, before it is saved.
    role: TeamRole,
    access: Draft<VaultId>,
    focus: FocusHandle,
    problem: Option<SharedString>,
    _changes: Subscription,
}

impl EventEmitter<DismissEvent> for PersonDialog {}

impl Focusable for PersonDialog {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// What a save did, up to the first problem.
struct Saved {
    has_role: bool,
    vaults: usize,
    problem: Option<SharedString>,
}

impl PersonDialog {
    pub(crate) fn open(
        team: &Entity<OpenTeam>,
        member: &UserId,
        window: &mut Window,
        cx: &mut App,
    ) {
        let details = team.read(cx).details();
        let Some(member) = details.and_then(|details| details.member(member)).cloned() else {
            return;
        };
        let title = name_of(&member);
        let dialog = cx.new(|cx| Self::new(team.clone(), member, cx));
        open_dialog(title, dialog, window, cx);
    }

    pub fn new(team: Entity<OpenTeam>, member: TeamMember, cx: &mut Context<Self>) -> Self {
        let vaults = team.read(cx).details().into_iter();
        let vaults = vaults.flat_map(|details| &details.vaults);
        let access = vaults.filter_map(|vault| {
            let mut members = vault.members.iter().flatten();
            let known = members.find(|known| known.user_id == member.user_id)?;
            Some((vault.id.clone(), known.role))
        });
        Self {
            access: Draft::new(access),
            _changes: cx.observe(&team, |_, _, cx| cx.notify()),
            team,
            role: member.role,
            member,
            focus: cx.focus_handle(),
            problem: None,
        }
    }

    pub fn set(&mut self, vault: VaultId, role: Option<Role>, cx: &mut Context<Self>) {
        self.access.set(vault, role);
        self.problem = None;
        cx.notify();
    }

    pub fn set_role(&mut self, role: TeamRole, cx: &mut Context<Self>) {
        self.role = role;
        self.problem = None;
        cx.notify();
    }

    pub fn save(&mut self, cx: &mut Context<Self>) {
        let Some(details) = self.team.read(cx).details() else {
            return;
        };
        let changes = details.vaults.iter().filter_map(|vault| {
            Some(Change {
                vault: vault.id.clone(),
                person: self.member.user_id.clone(),
                step: self.access.step(&vault.id)?,
                about: vault_name(&vault.name),
            })
        });
        let changes: Vec<_> = changes.collect();
        let vaults: Vec<_> = changes.iter().map(|change| change.vault.clone()).collect();
        let role = (self.role != self.member.role).then_some(self.role);
        let member = self.member.user_id.clone();
        self.problem = None;
        let this = cx.weak_entity();
        self.team.update(cx, |team, cx| {
            team.change(
                move |client, team| {
                    let set = role.map(|role| client.set_team_role(team, &member, role));
                    if let Some(Err(error)) = set {
                        return Saved {
                            has_role: false,
                            vaults: 0,
                            problem: Some(problem(&error)),
                        };
                    }
                    let (vaults, problem) = make_all(&changes, client, team);
                    Saved {
                        has_role: true,
                        vaults,
                        problem,
                    }
                },
                move |saved, cx| {
                    this.update(cx, |this, cx| {
                        if saved.has_role {
                            this.member.role = this.role;
                        }
                        for vault in &vaults[..saved.vaults] {
                            this.access.is_done(vault);
                        }
                        match saved.problem {
                            None => cx.emit(DismissEvent),
                            problem => this.problem = problem,
                        }
                        cx.notify();
                    })
                    .ok();
                },
                cx,
            );
        });
    }

    fn remove(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let team = self.team.read(cx);
        let Some(details) = team.details().cloned() else {
            return;
        };
        let own = team.own().clone();
        let answer = confirm_removal(&self.member, &own, &details, window, cx);
        let member = self.member.user_id.clone();
        cx.spawn(async move |this, cx| {
            if !answer.await {
                return;
            }
            this.update(cx, |this, cx| {
                this.problem = None;
                let dialog = cx.weak_entity();
                this.team.update(cx, |team, cx| {
                    team.change(
                        move |client, team| client.remove_team_member(team, &member),
                        move |removed: Result<()>, cx| {
                            dialog
                                .update(cx, |this, cx| match removed {
                                    Ok(()) => cx.emit(DismissEvent),
                                    Err(error) => {
                                        this.problem = Some(problem(&error));
                                        cx.notify();
                                    }
                                })
                                .ok();
                        },
                        cx,
                    );
                });
            })
            .ok();
        })
        .detach();
    }

    fn vault_rows(&self, cx: &Context<Self>) -> Vec<AccessRow> {
        let team = self.team.read(cx);
        let Some(details) = team.details() else {
            return Vec::new();
        };
        let id = &self.member.user_id;
        let vaults = details.vaults.iter().map(|vault| {
            let is_in = self.access.is_saved(&vault.id);
            let is_locked = vault.owner_id == *id || (is_in && !details.may_change(id, team.own()));
            let icon = match is_private(vault) {
                true => IconName::Lock,
                false => IconName::Book,
            };
            let color = cx.theme().colors.text_secondary;
            let (this, vault_id) = (cx.weak_entity(), vault.id.clone());
            AccessRow::new(
                format!("person.vault-{}", vault.name),
                vault_name(&vault.name),
                Icon::new(icon).color(color),
                self.access.role(&vault.id),
                move |role, _, cx| {
                    this.update(cx, |this, cx| this.set(vault_id.clone(), role, cx))
                        .ok();
                },
            )
            .detail(is_private(vault).then_some(tr!("Private")))
            .locked(is_locked)
        });
        vaults.collect()
    }

    /// Only the owner of the team decides who manages it.
    fn role_part(&self, cx: &Context<Self>) -> gpui::Div {
        let this = cx.weak_entity();
        let selected = TEAM_ROLES.iter().position(|role| *role == self.role);
        let choice = SegmentedControl::new(
            "person.role",
            tr!("Role in the Team"),
            [tr!("Admin"), tr!("Member")],
            selected.unwrap_or(1),
        )
        .size(ControlSize::Small)
        .on_select(move |role, _, cx| {
            this.update(cx, |this, cx| this.set_role(TEAM_ROLES[role], cx))
                .ok();
        });
        let text = match self.role {
            TeamRole::Admin => tr!("Creates vaults, invites people and decides who opens what"),
            _ => tr!("Sees only the vaults that are open to them"),
        };
        div()
            .flex()
            .flex_col()
            .gap(rems_from_px(4.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(Label::new(tr!("In the Team")))
                    .child(choice),
            )
            .child(note(text, cx))
    }
}

impl Render for PersonDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let team = self.team.read(cx);
        let is_running = team.is_running();
        let is_own = self.member.user_id == *team.own();
        let is_owner = team.details().is_some_and(|details| details.is_owner());
        let is_the_owner = self.member.role == TeamRole::Owner;
        let is_removable = !is_own && !is_the_owner && (is_owner || !self.member.role.is_manager());
        let vaults: Vec<_> = self.vault_rows(cx);
        let vaults = match vaults.is_empty() {
            true => note(tr!("This team has no vaults yet."), cx),
            false => div()
                .flex()
                .flex_col()
                .gap(rems_from_px(6.))
                .child(part_title(tr!("Vaults They Open")))
                .child(rows(
                    "person.vaults",
                    vaults.into_iter().map(IntoElement::into_any_element),
                    cx,
                )),
        };
        let remove = is_removable.then(|| {
            quiet_button(
                "person.remove",
                tr!("Remove from Team…"),
                is_running,
                press(cx, Self::remove),
            )
        });
        let is_changed = self.access.is_changed() || self.role != self.member.role;
        body(WIDTH)
            .track_focus(&self.focus)
            .child(header(name_of(&self.member), cx).detail(self.member.email.clone()))
            .children((is_owner && !is_the_owner).then(|| self.role_part(cx)))
            .child(vaults)
            .children(self.problem.clone().map(|text| dialog::problem(text, cx)))
            .child(footer(
                remove,
                [
                    button(
                        "person.cancel",
                        tr!("Cancel"),
                        false,
                        false,
                        press(cx, |_, _, cx| cx.emit(DismissEvent)),
                    ),
                    button(
                        "person.save",
                        tr!("Save"),
                        true,
                        is_running || !is_changed,
                        press(cx, |this, _, cx| this.save(cx)),
                    ),
                ],
            ))
    }
}
