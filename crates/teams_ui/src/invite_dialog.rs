use gpui::{
    App, AppContext, Context, DismissEvent, Div, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, ParentElement, Render, SharedString, Styled, Subscription,
    Window, div,
};
use language::{Text, tr};
use rustc_hash::FxHashMap;
use settings_ui::open_dialog;
use sync::{
    Role, VaultId,
    wire::{TeamRole, TeamVault},
};
use sync_client::{NewTeamInvite, VaultGrant};
use sync_ui::{
    InviteOutcome, SentInvite, SentInvites,
    dialog::{self, WIDTH, body, footer, header, note, part_title, press, rows},
    emails, emails_field,
    form::button,
};
use ui::{
    ControlSize, Icon, IconName, PopUpButton, TextField, TextFieldEvent, ThemeContext, rems_from_px,
};
use uuid::Uuid;

use crate::{
    OpenTeam,
    access::{AccessRow, Draft, FIRST_ROLE},
    open_team::is_private,
    problem, vault_name,
};

const ROLES: [(TeamRole, Text); 2] = [
    (TeamRole::Member, tr!("Member")),
    (TeamRole::Admin, tr!("Admin")),
];

/// Invites several people to a team at once, and lets them open some of its vaults.
pub struct InviteDialog {
    team: Entity<OpenTeam>,
    emails: Entity<TextField>,
    role: usize,
    access: Draft<VaultId>,
    /// The id of the invitation for each email, so that a second try does not invite twice.
    ids: FxHashMap<String, String>,
    sent: SentInvites,
    problem: Option<SharedString>,
    _subscriptions: [Subscription; 2],
}

impl EventEmitter<DismissEvent> for InviteDialog {}

impl Focusable for InviteDialog {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.emails.focus_handle(cx)
    }
}

impl InviteDialog {
    pub(crate) fn open(team: &Entity<OpenTeam>, window: &mut Window, cx: &mut App) {
        let dialog = cx.new(|cx| Self::new(team.clone(), window, cx));
        open_dialog(tr!("Invite People"), dialog, window, cx);
    }

    pub fn new(team: Entity<OpenTeam>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let emails = emails_field(window, cx);
        let open = Self::vaults(team.read(cx)).filter(|vault| !is_private(vault));
        let wanted: Vec<_> = open.map(|vault| vault.id.clone()).collect();
        let mut access = Draft::new([]);
        for vault in wanted {
            access.set(vault, Some(FIRST_ROLE));
        }
        Self {
            _subscriptions: [
                cx.observe(&team, |_, _, cx| cx.notify()),
                cx.subscribe(&emails, |this, _, event, cx| match event {
                    TextFieldEvent::Submitted => this.send(cx),
                    TextFieldEvent::Changed => {
                        this.problem = None;
                        cx.notify();
                    }
                    TextFieldEvent::Cancelled | TextFieldEvent::Blurred => {}
                }),
            ],
            team,
            emails,
            role: 0,
            access,
            ids: FxHashMap::default(),
            sent: SentInvites::default(),
            problem: None,
        }
    }

    /// The vaults that an invitation can open. An older server cannot do that.
    fn vaults(team: &OpenTeam) -> impl Iterator<Item = &TeamVault> {
        let details = team
            .details()
            .filter(|details| details.server.team_invite_vaults);
        details.into_iter().flat_map(|details| &details.vaults)
    }

    pub fn set_vault(&mut self, vault: VaultId, role: Option<Role>, cx: &mut Context<Self>) {
        self.access.set(vault, role);
        cx.notify();
    }

    pub fn send(&mut self, cx: &mut Context<Self>) {
        let emails = match emails(&self.emails.read(cx).text(cx)) {
            Ok(emails) if emails.is_empty() => return,
            Ok(emails) => emails,
            Err(problem) => {
                self.problem = Some(problem);
                return cx.notify();
            }
        };
        self.invite(emails, cx);
    }

    /// Sends the invitations that did not leave.
    fn try_again(&mut self, cx: &mut Context<Self>) {
        self.invite(self.sent.failed(), cx);
    }

    fn invite(&mut self, emails: Vec<String>, cx: &mut Context<Self>) {
        self.problem = None;
        let vaults = self.access.wanted().map(|(vault, role)| VaultGrant {
            vault: vault.clone(),
            role,
        });
        let vaults: Vec<_> = vaults.collect();
        let invites = emails.into_iter().map(|email| {
            let id = self.ids.entry(email.clone());
            NewTeamInvite {
                id: id.or_insert_with(|| Uuid::new_v4().to_string()).clone(),
                email,
                role: ROLES[self.role].0,
                vaults: vaults.clone(),
            }
        });
        let invites: Vec<_> = invites.collect();
        let this = cx.weak_entity();
        self.team.update(cx, |team, cx| {
            team.change(
                move |client, team| {
                    let sent = invites.into_iter().map(|invite| SentInvite {
                        outcome: match client.invite_to_team(team, &invite) {
                            Ok(created) => InviteOutcome::Sent(created.link),
                            Err(error) => InviteOutcome::Failed(problem(&error)),
                        },
                        email: invite.email,
                    });
                    sent.collect::<Vec<_>>()
                },
                move |sent, cx| {
                    this.update(cx, |this, cx| {
                        this.sent.keep(sent);
                        cx.notify();
                    })
                    .ok();
                },
                cx,
            );
        });
    }

    fn vault_part(&self, cx: &Context<Self>) -> Option<Div> {
        let vaults = Self::vaults(self.team.read(cx)).map(|vault| {
            let icon = match is_private(vault) {
                true => IconName::Lock,
                false => IconName::Book,
            };
            let color = cx.theme().colors.text_secondary;
            let (this, id) = (cx.weak_entity(), vault.id.clone());
            AccessRow::new(
                format!("team-invite.vault-{}", vault.name),
                vault_name(&vault.name),
                Icon::new(icon).color(color),
                self.access.role(&vault.id),
                move |role, _, cx| {
                    this.update(cx, |this, cx| this.set_vault(id.clone(), role, cx))
                        .ok();
                },
            )
            .detail(is_private(vault).then_some(tr!("Private")))
            .into_any_element()
        });
        let vaults: Vec<_> = vaults.collect();
        (!vaults.is_empty()).then(|| {
            div()
                .flex()
                .flex_col()
                .gap(rems_from_px(6.))
                .child(part_title(tr!("They Can Open")))
                .child(rows("team-invite.vaults", vaults, cx))
        })
    }

    fn form(&self, team: &str, cx: &Context<Self>) -> Div {
        let state = self.team.read(cx);
        let is_owner = state.details().is_some_and(|details| details.is_owner());
        let count = emails(&self.emails.read(cx).text(cx)).map_or(1, |emails| emails.len());
        let role = is_owner.then(|| {
            let this = cx.weak_entity();
            PopUpButton::new(
                "team-invite.role",
                tr!("Role in the Team"),
                ROLES.map(|(_, name)| name),
                self.role,
            )
            .size(ControlSize::Regular)
            .on_select(move |role, _, cx| {
                this.update(cx, |this, cx| {
                    this.role = role;
                    cx.notify();
                })
                .ok();
            })
        });
        let field = div()
            .debug_selector(|| "team-invite.emails".to_owned())
            .flex_1()
            .min_w_0()
            .child(self.emails.clone());
        let text = match ROLES[self.role].0 {
            TeamRole::Admin => {
                tr!("Admins create vaults, invite people and decide who opens what.")
            }
            _ => tr!("Members see only the vaults that are open to them."),
        };
        let has_private = Self::vaults(state)
            .any(|vault| is_private(vault) && self.access.role(&vault.id).is_some());
        let private = has_private.then(|| {
            note(
                tr!("A private vault opens for them once someone who has access uses Pitaya."),
                cx,
            )
        });
        let label = match count {
            0 | 1 => tr!("Invite").to_string(),
            count => tr!("Invite {count} People"),
        };
        body(WIDTH)
            .child(header(tr!("Invite to {team}"), cx))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(rems_from_px(6.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(rems_from_px(8.))
                            .child(field)
                            .children(role),
                    )
                    .child(note(text, cx)),
            )
            .children(self.vault_part(cx))
            .children(private)
            .children(self.problem.clone().map(|text| dialog::problem(text, cx)))
            .child(footer(
                None,
                [
                    button(
                        "team-invite.cancel",
                        tr!("Cancel"),
                        false,
                        false,
                        press(cx, |_, _, cx| cx.emit(DismissEvent)),
                    ),
                    button(
                        "team-invite.send",
                        label,
                        true,
                        count == 0 || state.is_running(),
                        press(cx, |this, _, cx| this.send(cx)),
                    ),
                ],
            ))
    }

    fn result(&self, cx: &Context<Self>) -> Div {
        let state = self.team.read(cx);
        let sends_email = state.details().is_some_and(|details| details.server.email);
        let text = match sends_email {
            true => tr!("Each person gets an email. The link does the same and works for 7 days."),
            false => {
                tr!(
                    "This server sends no email, so send each person their link. It works for 7 \
                     days."
                )
            }
        };
        let again = (!self.sent.failed().is_empty()).then(|| {
            button(
                "team-invite.again",
                tr!("Try Again"),
                false,
                state.is_running(),
                press(cx, |this, _, cx| this.try_again(cx)),
            )
        });
        body(WIDTH)
            .child(header(self.sent.title(), cx))
            .child(note(text, cx))
            .child(self.sent.list("team-invite"))
            .child(footer(
                again,
                [button(
                    "team-invite.done",
                    tr!("Done"),
                    true,
                    false,
                    press(cx, |_, _, cx| cx.emit(DismissEvent)),
                )],
            ))
    }
}

impl Render for InviteDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.sent.is_empty() {
            return self.result(cx);
        }
        let details = self.team.read(cx).details();
        let name = details.map_or_else(String::new, |details| details.team.name.clone());
        self.form(&name, cx)
    }
}
