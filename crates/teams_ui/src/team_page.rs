use std::{fs, path::Path};

use gpui::{
    App, AppContext, Context, Div, Entity, InteractiveElement, IntoElement, ParentElement,
    PathPromptOptions, Render, SharedString, Styled, Subscription, Window, div, px,
};
use jiff::Timestamp;
use language::tr;
use settings_ui::{SettingsRow, SettingsSection};
use sync::{
    TeamId, UserId,
    wire::{TeamInvite, TeamMember, TeamVault},
};
use sync_ui::{
    AccountLists, LOST, SyncAccount, VaultPlace, WAITING,
    dialog::{press, quiet_button},
    form::{button, buttons, confirm, face, field, role_name, time},
    new_vault_in, sentence,
};
use ui::{
    Button, ButtonVariant, ControlSize, IconName, Label, LabelSize, SegmentedControl, Spinner,
    TextField, TextFieldEvent, ThemeContext, Tone, rems_from_px,
};
use workspace::open_vault;

use crate::{
    Details, InviteDialog, OpenTeam, PersonDialog, VaultDialog, invited_vaults,
    leaving::confirm_removal, name_of, open_team::is_private, team_role_name, vault_name,
};

const FACE: f32 = 28.;
const IMAGE: f32 = 36.;
/// From how many people on it takes a search to find one.
const MANY_PEOPLE: usize = 8;
/// What the server takes when it does not say it.
const LARGEST_IMAGE: u64 = 2 * MEGABYTE;
const MEGABYTE: u64 = 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Vaults,
    People,
    Settings,
}

/// One team: its vaults, its people, and for its managers its settings.
pub struct TeamPage {
    team: Entity<OpenTeam>,
    /// Which of the vaults are on this computer.
    lists: Entity<AccountLists>,
    part: Part,
    search: Entity<TextField>,
    name: Entity<TextField>,
    /// The name that the server had when the field was filled.
    known_name: Option<String>,
    _subscriptions: [Subscription; 5],
}

/// Something short about a row that nobody can press.
fn pill(text: impl Into<SharedString>, cx: &App) -> Div {
    let text = Label::new(text).size(LabelSize::Small);
    div()
        .px(rems_from_px(8.))
        .rounded_full()
        .bg(cx.theme().colors.fill_selected)
        .child(text.tone(Tone::Secondary))
}

fn read_image(path: &Path, max: u64) -> Result<Vec<u8>, SharedString> {
    let size = fs::metadata(path).map_err(|error| sentence(&error))?.len();
    if size > max {
        return Err(tr!("The image is larger than {max} MB", max = max / MEGABYTE).into());
    }
    fs::read(path).map_err(|error| sentence(&error))
}

impl TeamPage {
    pub fn new(
        account: Entity<SyncAccount>,
        id: TeamId,
        own: UserId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let team = cx.new(|cx| OpenTeam::new(account, id, own, cx));
        let search = cx.new(|cx| {
            TextField::search(tr!("Find People"), window, cx)
                .placeholder(tr!("Name or email"))
                .size(ControlSize::Small)
        });
        let name = cx.new(|cx| TextField::new(tr!("Name of the Team"), window, cx));
        let lists = AccountLists::of(cx);
        Self {
            _subscriptions: [
                cx.observe(&team, |this, _, cx| this.follow(cx)),
                cx.observe(&lists, |_, _, cx| cx.notify()),
                cx.observe_window_activation(window, |this, window, cx| {
                    if window.is_window_active() {
                        this.team.update(cx, OpenTeam::read);
                    }
                }),
                cx.subscribe(&search, |_, _, event, cx| {
                    if matches!(event, TextFieldEvent::Changed) {
                        cx.notify();
                    }
                }),
                cx.subscribe(&name, |this, _, event, cx| match event {
                    TextFieldEvent::Submitted | TextFieldEvent::Blurred => this.rename(cx),
                    TextFieldEvent::Changed | TextFieldEvent::Cancelled => {}
                }),
            ],
            team,
            lists,
            part: Part::Vaults,
            search,
            name,
            known_name: None,
        }
    }

    pub fn team(&self) -> &Entity<OpenTeam> {
        &self.team
    }

    fn follow(&mut self, cx: &mut Context<Self>) {
        let details = self.team.read(cx).details();
        let name = details.map(|details| details.team.name.clone());
        if let Some(name) = name.filter(|name| self.known_name.as_ref() != Some(name)) {
            let typed = self.name.read(cx).text(cx);
            if self.known_name.as_deref().unwrap_or_default() == typed {
                self.name.update(cx, |field, cx| field.set_text(&name, cx));
            }
            self.known_name = Some(name);
        }
        cx.notify();
    }

    fn rename(&mut self, cx: &mut Context<Self>) {
        let Some(known) = self.known_name.clone() else {
            return;
        };
        let name = self.name.read(cx).text(cx).trim().to_owned();
        if name.is_empty() {
            self.name.update(cx, |field, cx| field.set_text(&known, cx));
        } else if name != known {
            self.team.update(cx, |team, cx| {
                team.apply(
                    move |client, id| client.rename_team(id, &name).map(drop),
                    cx,
                );
            });
        }
    }

    fn choose_image(&mut self, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(tr!("Choose").into()),
        });
        let details = self.team.read(cx).details();
        let max = details.and_then(|details| details.server.max_photo_bytes);
        let max = max.unwrap_or(LARGEST_IMAGE);
        self.team.update(cx, |_, cx| {
            cx.spawn(async move |team, cx| {
                let read = match chosen.await {
                    Ok(Ok(Some(paths))) => {
                        let Some(path) = paths.into_iter().next() else {
                            return;
                        };
                        cx.background_spawn(async move { read_image(&path, max) })
                            .await
                    }
                    Ok(Err(error)) => Err(sentence(&error)),
                    Ok(Ok(None)) | Err(_) => return,
                };
                team.update(cx, |team, cx| match read {
                    Ok(bytes) => team.apply(
                        move |client, id| client.set_team_image(id, bytes).map(drop),
                        cx,
                    ),
                    Err(problem) => team.fail(problem, cx),
                })
                .ok();
            })
            .detach();
        });
    }

    fn new_vault(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.team.read(cx);
        if let Some(details) = state.details() {
            let (team, account) = (details.team.clone(), state.account().clone());
            new_vault_in(team, account, window, cx);
        }
    }

    fn cancel_invite(&mut self, id: String, cx: &mut Context<Self>) {
        self.team.update(cx, |team, cx| {
            team.apply(move |client, team| client.cancel_team_invite(team, &id), cx);
        });
    }

    fn leave(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.team.read(cx);
        let own = state.own().clone();
        let Some(details) = state.details().cloned() else {
            return;
        };
        let Some(member) = details.member(&own) else {
            return;
        };
        let answer = confirm_removal(member, &own, &details, window, cx);
        cx.spawn(async move |this, cx| {
            if answer.await {
                this.update(cx, |this, cx| {
                    this.team.update(cx, |team, cx| {
                        team.apply(move |client, id| client.remove_team_member(id, &own), cx);
                    });
                })
                .ok();
            }
        })
        .detach();
    }

    fn delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(details) = self.team.read(cx).details() else {
            return;
        };
        let answer = confirm(
            tr!("Delete “{name}”?", name = details.team.name),
            tr!(
                "Its vaults stay. Each becomes a personal vault of its owner, and whoever has \
                 access keeps it."
            ),
            tr!("Delete Team"),
            window,
            cx,
        );
        cx.spawn(async move |this, cx| {
            if answer.await {
                this.update(cx, |this, cx| {
                    this.team.update(cx, |team, cx| {
                        team.apply(|client, id| client.delete_team(id), cx);
                    });
                })
                .ok();
            }
        })
        .detach();
    }

    fn vault_row(&self, vault: &TeamVault, details: &Details, cx: &Context<Self>) -> SettingsRow {
        let people = vault
            .member_count
            .map(|count| tr!(count, one: "{count} person", other: "{count} people"));
        let private = is_private(vault).then(|| tr!("Private").to_string());
        let account = self.team.read(cx).account();
        let lists = self.lists.read(cx);
        let place = lists.place_of(account, &vault.id, cx);
        let obstacle = match place {
            Some(VaultPlace::Waiting) => Some(WAITING),
            Some(VaultPlace::Lost) => Some(LOST),
            _ => None,
        };
        let facts = people
            .into_iter()
            .chain(private)
            .chain(obstacle.map(|text| text.to_string()));
        let facts: Vec<_> = facts.collect();
        let name = vault_name(&vault.name);
        let row = SettingsRow::new(format!("team.vault-{}", vault.id), name.clone())
            .icon(match is_private(vault) {
                true => IconName::Lock,
                false => IconName::Book,
            })
            .description(facts.join(" · "))
            .problem(lists.problem_of(&vault.id).cloned())
            .child(match vault.role {
                Some(role) => pill(role_name(role), cx),
                None => pill(tr!("You are not in it"), cx),
            });
        let row = match place {
            Some(VaultPlace::Here(folder)) => row.child(button(
                format!("team.open-{name}"),
                tr!("Open"),
                false,
                false,
                move |_, cx| {
                    let folder = folder.clone();
                    cx.defer(|cx| open_vault(folder, None, cx));
                },
            )),
            Some(VaultPlace::Elsewhere(remote)) => {
                let (lists, account) = (self.lists.clone(), account.clone());
                row.child(button(
                    format!("team.download-{name}"),
                    tr!("Download…"),
                    false,
                    self.lists.read(cx).is_busy(),
                    move |window, cx| {
                        AccountLists::download(&lists, &account, &remote, window, cx);
                    },
                ))
            }
            Some(VaultPlace::Busy(what)) => {
                row.child(Spinner::new(format!("team.busy-{}", vault.id), what))
            }
            Some(VaultPlace::Waiting | VaultPlace::Lost) | None => row,
        };
        if !details.is_manager() {
            return row;
        }
        let id = vault.id.clone();
        row.child(button(
            format!("team.access-{name}"),
            tr!("Who Has Access…"),
            false,
            false,
            press(cx, move |this, window, cx| {
                VaultDialog::open(&this.team, &id, window, cx);
            }),
        ))
    }

    fn vaults(&self, details: &Details, cx: &Context<Self>) -> SettingsSection {
        let rows = details.vaults.iter();
        let rows: Vec<_> = rows
            .map(|vault| self.vault_row(vault, details, cx))
            .collect();
        let section = SettingsSection::untitled();
        if !rows.is_empty() {
            return section.children(rows);
        }
        let (title, text) = match details.is_manager() {
            true => (
                tr!("No Vaults Yet"),
                tr!("A vault of the team belongs to its people, also after someone leaves."),
            ),
            false => (
                tr!("No Vault Is Open to You Yet"),
                tr!("They show here once someone who manages the team gives you access."),
            ),
        };
        section.child(SettingsRow::new("team.no-vaults", title).description(text))
    }

    fn invite_row(&self, invite: &TeamInvite, cx: &Context<Self>) -> SettingsRow {
        let expires = invite.expires_at.as_ref();
        let expires = expires.and_then(|at| at.parse::<Timestamp>().ok());
        let vaults = invited_vaults(invite);
        let facts = [
            Some(team_role_name(invite.role).to_string()),
            (!vaults.is_empty()).then(|| tr!("opens {vaults}")),
            expires.map(|at| tr!("until {at}", at = time(at))),
        ];
        let facts: Vec<_> = facts.into_iter().flatten().collect();
        let id = invite.id.clone();
        let cancel = press(cx, move |this, _, cx| this.cancel_invite(id.clone(), cx));
        let cancel = Button::new(format!("team.cancel-{}", invite.email), tr!("Cancel"))
            .variant(ButtonVariant::Ghost)
            .disabled(self.team.read(cx).is_running())
            .on_click(move |_, window, cx| cancel(window, cx));
        SettingsRow::new(format!("team.invite-{}", invite.id), invite.email.clone())
            .icon(IconName::Mail)
            .description(facts.join(" · "))
            .child(cancel)
    }

    fn person_row(
        &self,
        member: &TeamMember,
        details: &Details,
        cx: &Context<Self>,
    ) -> SettingsRow {
        let team = self.team.read(cx);
        let is_own = member.user_id == *team.own();
        let name = name_of(member);
        let photo = team.picture(member.photo.as_ref());
        let title = match is_own {
            true => tr!("{name} (you)"),
            false => name.to_string(),
        };
        let row = SettingsRow::new(format!("team.person-{}", member.email), title)
            .picture(face(photo, &name, px(FACE), cx))
            .description(member.email.clone())
            .child(
                pill(team_role_name(member.role), cx)
                    .debug_selector(|| format!("team.role-{}", member.email)),
            );
        if !details.is_manager() {
            return row;
        }
        let id = member.user_id.clone();
        row.on_open(press(cx, move |this, window, cx| {
            PersonDialog::open(&this.team, &id, window, cx);
        }))
    }

    fn people(&self, details: &Details, cx: &Context<Self>) -> Div {
        let has_many = details.members.len() + details.invites.len() > MANY_PEOPLE;
        let query = match has_many {
            true => self.search.read(cx).text(cx).trim().to_lowercase(),
            false => String::new(),
        };
        let is_found = |name: &str, email: &str| {
            name.to_lowercase().contains(&query) || email.to_lowercase().contains(&query)
        };
        let invites: Vec<_> = details
            .invites
            .iter()
            .filter(|invite| is_found("", &invite.email))
            .map(|invite| self.invite_row(invite, cx))
            .collect();
        let people: Vec<_> = details
            .members
            .iter()
            .filter(|member| is_found(&member.display_name, &member.email))
            .map(|member| self.person_row(member, details, cx))
            .collect();
        let is_nobody = people.is_empty() && invites.is_empty();
        let people = SettingsSection::new(tr!("People"))
            .action(pill(details.members.len().to_string(), cx))
            .children(people)
            .children(is_nobody.then(|| SettingsRow::new("team.nobody", tr!("Nobody Found"))));
        div()
            .flex()
            .flex_col()
            .gap(rems_from_px(22.))
            .children(has_many.then(|| self.search.clone()))
            .children(
                (!invites.is_empty())
                    .then(|| SettingsSection::new(tr!("Waiting for an Answer")).children(invites)),
            )
            .child(people)
            .children((!details.is_manager()).then(|| self.leave_section(cx)))
    }

    fn leave_section(&self, cx: &Context<Self>) -> SettingsSection {
        let is_running = self.team.read(cx).is_running();
        let leave = button(
            "team.leave",
            tr!("Leave Team…"),
            false,
            is_running,
            press(cx, Self::leave),
        );
        SettingsSection::untitled().child(
            SettingsRow::new("team.leave-row", tr!("Leave This Team"))
                .description(tr!("You go out of all its vaults"))
                .child(leave),
        )
    }

    fn settings(&self, details: &Details, cx: &Context<Self>) -> Div {
        let team = self.team.read(cx);
        let is_running = team.is_running();
        let image = team.picture(details.team.image.as_ref());
        let choose = button(
            "team.choose-image",
            tr!("Choose…"),
            false,
            is_running,
            press(cx, |this, _, cx| this.choose_image(cx)),
        );
        let remove = details.team.image.as_ref().map(|_| {
            let remove = press(cx, |this, _, cx| {
                this.team.update(cx, |team, cx| {
                    team.apply(|client, id| client.remove_team_image(id), cx);
                });
            });
            quiet_button("team.remove-image", tr!("Remove"), is_running, remove)
        });
        let image = SettingsRow::new("team.image", tr!("Image"))
            .picture(face(image, &details.team.name, px(IMAGE), cx))
            .children(remove)
            .child(choose);
        let image = match details.server.plans && details.is_owner() {
            true => image.description(tr!("Counts toward your space")),
            false => image,
        };
        let look = SettingsSection::untitled().child(image).child(field(
            "team.name",
            tr!("Name"),
            self.name.clone(),
        ));
        let end = match details.is_owner() {
            true => SettingsSection::untitled().child(
                SettingsRow::new("team.delete-row", tr!("Delete This Team"))
                    .description(tr!("Its vaults stay with their owners"))
                    .child(button(
                        "team.delete",
                        tr!("Delete Team…"),
                        false,
                        is_running,
                        press(cx, Self::delete),
                    )),
            ),
            false => self.leave_section(cx),
        };
        div()
            .flex()
            .flex_col()
            .gap(rems_from_px(22.))
            .child(look)
            .child(end)
    }

    fn top(&self, details: &Details, cx: &Context<Self>) -> Div {
        let parts: &[(Part, &str)] = match details.is_manager() {
            true => &[
                (Part::Vaults, tr!("Vaults").as_str()),
                (Part::People, tr!("People").as_str()),
                (Part::Settings, tr!("Settings").as_str()),
            ],
            false => &[
                (Part::Vaults, tr!("Vaults").as_str()),
                (Part::People, tr!("People").as_str()),
            ],
        };
        let shown = self.shown_part(details);
        let selected = parts.iter().position(|(part, _)| *part == shown);
        let this = cx.weak_entity();
        let choice = SegmentedControl::new(
            "team.part",
            tr!("Part of the Team"),
            parts.iter().map(|(_, name)| *name),
            selected.unwrap_or_default(),
        )
        .on_select(move |index, _, cx| {
            this.update(cx, |this, cx| {
                this.part = [Part::Vaults, Part::People, Part::Settings][index];
                cx.notify();
            })
            .ok();
        });
        let action = match shown {
            Part::Vaults => Some(button(
                "team.new-vault",
                tr!("New Vault…"),
                true,
                false,
                press(cx, Self::new_vault),
            )),
            Part::People => Some(button(
                "team.invite",
                tr!("Invite…"),
                true,
                false,
                press(cx, |this, window, cx| {
                    InviteDialog::open(&this.team, window, cx);
                }),
            )),
            Part::Settings => None,
        };
        let action = action.filter(|_| details.is_manager());
        div()
            .flex()
            .items_center()
            .justify_between()
            .min_h(rems_from_px(28.))
            .child(
                div()
                    .debug_selector(|| "team.part".to_owned())
                    .child(choice),
            )
            .children(action)
    }

    /// Someone who stops managing the team loses its settings.
    fn shown_part(&self, details: &Details) -> Part {
        match self.part {
            Part::Settings if !details.is_manager() => Part::Vaults,
            part => part,
        }
    }
}

impl Render for TeamPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page = div().flex().flex_col().gap(rems_from_px(18.));
        let team = self.team.read(cx);
        let problem = team.problem().map(|problem| {
            SettingsSection::untitled().child(buttons("team.problem", Some(problem), []))
        });
        let Some(details) = team.details() else {
            return match problem {
                Some(problem) => page.child(problem),
                None => page.child(Spinner::new("team.reading", tr!("Asking the server"))),
            };
        };
        let part = match self.shown_part(details) {
            Part::Vaults => self.vaults(details, cx).into_any_element(),
            Part::People => self.people(details, cx).into_any_element(),
            Part::Settings => self.settings(details, cx).into_any_element(),
        };
        page.child(self.top(details, cx))
            .children(problem)
            .child(part)
    }
}
