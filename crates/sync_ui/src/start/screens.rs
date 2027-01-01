use std::path::Path;

use gpui::{
    App, Context, Div, FontWeight, InteractiveElement, IntoElement, ParentElement, Render,
    SharedString, Styled, Window, div, prelude::FluentBuilder, relative,
};
use jiff::Timestamp;
use onboarding::pieces::{
    TILE, WIDTH, day, field, form, frame, line, link, links, location, main_button, named, note,
    picture, question, screen, tile, way,
};
use onboarding::{
    bridge::{Talk, from_browser, returned, to_server},
    motion::{Screen, falling, filling, here, refused, spelled},
};
use sync::{
    Role,
    wire::{RemoteVault, VaultInvite},
};
use ui::{
    Checkbox, IconName, Label, LabelSize, Spinner, ThemeContext, ThemeFont, Tone, copy_secret,
    rems_from_px,
};

use super::{
    AccountStart, Arrival, NewVault, Stage, Way,
    invitation::{may, who_invites},
    way_into,
};
use crate::{
    SyncAccount, SyncServices, account_vaults::name_of, form::size, invitations::vault_name,
    vault_choice::protection,
};

const FAILED: &str = "This did not work";

type Act = fn(&mut AccountStart, &mut Window, &mut Context<AccountStart>);

pub(super) fn press(
    cx: &Context<AccountStart>,
    act: Act,
) -> impl Fn(&mut Window, &mut App) + 'static {
    let this = cx.weak_entity();
    move |window, cx| {
        this.update(cx, |this, cx| act(this, window, cx)).ok();
    }
}

pub(super) fn counted(count: u64, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

pub(crate) fn people(vault: &RemoteVault) -> Option<String> {
    let role = match vault.role {
        Role::Owner => "You own it",
        Role::Admin => "You can manage it",
        Role::Editor => "You can edit",
        Role::Viewer | Role::Guest | Role::Unknown => "You can read",
    };
    match vault.member_count {
        Some(0 | 1) => Some("Only you".to_owned()),
        Some(count) => Some(format!("{count} people · {role}")),
        None => Some(role.to_owned()),
    }
}

pub(crate) fn contents(vault: &RemoteVault) -> [Option<String>; 2] {
    let summary = vault.summary.as_ref();
    let changed = summary.and_then(|summary| summary.last_change_at.as_ref()?.parse().ok());
    let changed = changed.map(|at: Timestamp| match day(at).as_str() {
        near @ ("Today" | "Yesterday") => format!("Changed {}", near.to_lowercase()),
        date => format!("Changed {date}"),
    });
    [
        summary.map(|summary| counted(summary.note_count, "note", "notes")),
        changed,
    ]
}

pub(crate) fn facts(facts: impl IntoIterator<Item = Option<String>>) -> String {
    let facts: Vec<_> = facts.into_iter().flatten().collect();
    facts.join(" · ")
}

/// A few words in a frame about what the person looks at.
pub(super) fn card(
    icon: IconName,
    title: SharedString,
    text: &'static str,
    end: Div,
    cx: &App,
) -> Div {
    let words = div()
        .flex_1()
        .min_w_0()
        .child(Label::new(title).weight(FontWeight::MEDIUM))
        .child(
            Label::new(text)
                .size(LabelSize::Small)
                .tone(Tone::Secondary),
        );
    let card = div()
        .px(rems_from_px(12.))
        .py(rems_from_px(8.))
        .flex()
        .items_center()
        .gap(rems_from_px(10.));
    let card = card.child(tile(icon, TILE, false, cx));
    frame(cx).child(card.child(words).child(end))
}

impl AccountStart {
    /// Nothing for the official server, which has no name that people know.
    pub(super) fn own_server(&self, cx: &App) -> Option<SharedString> {
        let server = self.account.as_ref()?.read(cx).server().clone();
        let official = cx.global::<SyncServices>().official.as_ref();
        (official != Some(&server)).then(|| server.to_string().into())
    }

    pub(super) fn ask(&self, words: [Div; 2], picture: Option<Div>, cx: &App) -> Screen {
        question(words, picture, self.problem.clone(), cx)
    }

    /// The picture of a screen that the browser may have led to.
    fn next_picture(&self, icon: IconName, cx: &App) -> Div {
        match self.is_from_browser {
            true => returned(icon, cx),
            false => picture(icon, true, cx),
        }
    }

    fn server(&self, has_failed: bool, cx: &Context<Self>) -> Screen {
        let written = self.address.read(cx).text(cx);
        let label = match self.is_busy {
            true => "Looking for the Server",
            false => "Connect",
        };
        let hint = match written.trim_start().starts_with("http://") {
            true => "Without https, use it only in a network that you trust.",
            false => "At home, use the address and the port, such as http://192.168.0.10:8080.",
        };
        let is_ready = !self.is_busy && !written.trim().is_empty();
        let talk = match (self.is_busy, has_failed && self.problem.is_some()) {
            (true, _) => Talk::Waiting,
            (false, true) => Talk::Failed,
            (false, false) => Talk::Quiet,
        };
        self.ask(
            screen(
                "Where is your server?",
                "The address only says which server to talk to. You still sign in with your account.",
            ),
            Some(to_server(talk, cx)),
            cx,
        )
        .child(
            form().child(
                field("Address").child(named("start.address").child(self.address.clone())),
            ),
        )
        .child(note(hint))
        .child(main_button(
            "start.go",
            label,
            is_ready,
            press(cx, Self::use_address),
        ))
    }

    fn connecting(&self, cx: &Context<Self>) -> Screen {
        let host = self.own_server(cx);
        let place = host.unwrap_or_else(|| "your account".into());
        if self.problem.is_some() {
            return self
                .ask(
                    screen(FAILED, format!("Pitaya could not reach {place}.")),
                    Some(picture(IconName::CloudOff, false, cx)),
                    cx,
                )
                .child(main_button(
                    "start.go",
                    "Try Again",
                    true,
                    press(cx, Self::try_again),
                ));
        }
        waiting("Connecting", format!("Asking {place}."), cx)
    }

    fn browser(&self, shows_code: bool, is_over: bool, cx: &Context<Self>) -> Screen {
        let text = match (self.is_unclaimed, self.own_server(cx).is_some()) {
            (true, _) => {
                "Nobody has an account on this server yet. Create the first one on the page that \
                 opened."
            }
            (false, true) => {
                "Sign in on the page of your server. Pitaya goes on by itself when you are done."
            }
            (false, false) => {
                "Sign in or create your account on the page that opened. Pitaya goes on by itself \
                 when you are done."
            }
        };
        let talk = match (is_over, self.problem.is_some()) {
            (true, _) => Talk::Answered,
            (false, true) => Talk::Quiet,
            (false, false) => Talk::Waiting,
        };
        let server = self.own_server(cx).map(|server| {
            let text = "Check that the browser shows this address";
            card(IconName::Server, server, text, div(), cx)
        });
        let screen = self
            .ask(
                screen("Continue in the browser", text),
                Some(from_browser(talk, cx)),
                cx,
            )
            .children(server);
        if !shows_code {
            return screen.child(
                links()
                    .child(link(
                        "start.open-page",
                        "Open the page again",
                        press(cx, Self::open_browser),
                    ))
                    .child(link(
                        "start.has-code",
                        "I have a code",
                        press(cx, Self::show_code),
                    )),
            );
        }
        let is_ready = !self.is_busy && !self.code.read(cx).text(cx).trim().is_empty();
        screen
            .child(form().child(
                field("Code from the page").child(named("start.code").child(self.code.clone())),
            ))
            .child(main_button(
                "start.go",
                "Continue",
                is_ready,
                press(cx, Self::use_code),
            ))
            .child(links().child(link(
                "start.open-page",
                "Open the page again",
                press(cx, Self::open_browser),
            )))
    }

    fn unlock_screen(&self, cx: &Context<Self>) -> Screen {
        let account = self.account.as_ref().map(|account| account.read(cx));
        let email = account.and_then(SyncAccount::signed_in);
        let email = email.map(|account| account.email.clone());
        let email = email.unwrap_or_default();
        let is_ready = !self.is_busy && !self.password.read(cx).is_empty();
        let label = if self.is_busy { "Opening" } else { "Open" };
        self.ask(
            screen(
                "Enter your password",
                format!(
                    "This vault is private. The password of {email}, or its recovery key, opens it \
                     on this computer. You are asked once."
                ),
            ),
            Some(self.next_picture(IconName::Lock, cx)),
            cx,
        )
        .child(
            form().child(field("Password or recovery key").child(refused(
                self.refusals,
                named("start.password").child(self.password.clone()),
            ))),
        )
        .child(main_button(
            "start.go",
            label,
            is_ready,
            press(cx, Self::unlock),
        ))
        .child(links().child(link(
            "start.forgot",
            "I forgot my password",
            press(cx, Self::forgot),
        )))
    }

    fn new_key(&self, is_saved: bool, cx: &Context<Self>) -> Screen {
        let account = self.account.as_ref().map(|account| account.read(cx));
        let key = account.and_then(SyncAccount::new_recovery_key);
        let key = key.map(|key| SharedString::from(key.to_printable().as_str().to_owned()));
        let key = key.unwrap_or_default();
        let theme = cx.theme();
        let words = div()
            .debug_selector(|| "start.new-key".to_owned())
            .p(rems_from_px(12.))
            .text_center()
            .theme_font(&theme.fonts.mono)
            .line_height(relative(1.6));
        let words = spelled(&key, words);
        let this = cx.weak_entity();
        let toggle = move |is_on: bool, _: &mut Window, cx: &mut App| {
            this.update(cx, |this, cx| {
                if let Stage::NewKey { is_saved } = &mut this.stage {
                    *is_saved = is_on;
                    cx.notify();
                }
            })
            .ok();
        };
        let saved = Checkbox::new(
            "start.key-saved",
            "I saved the key in a safe place",
            is_saved,
        )
        .on_toggle(toggle);
        let copy = link("start.copy-key", "Copy", move |window, cx| {
            copy_secret(&key, window, cx);
        });
        let row = div()
            .w(rems_from_px(WIDTH))
            .max_w_full()
            .mt(rems_from_px(10.))
            .flex()
            .items_center()
            .child(named("start.key-saved").child(saved))
            .child(div().flex_1())
            .child(copy);
        self.ask(
            screen(
                "Save your recovery key",
                "If you forget the password, only this key opens your notes. It shows only once, \
                 and nobody else has a copy.",
            ),
            Some(self.next_picture(IconName::Key, cx)),
            cx,
        )
        .child(frame(cx).child(words))
        .child(row)
        .child(main_button(
            "start.go",
            "Continue",
            is_saved,
            press(cx, |this, _, cx| {
                if let Some(account) = &this.account {
                    account.update(cx, SyncAccount::recovery_key_is_saved);
                }
            }),
        ))
    }

    fn vault_line(&self, vault: &RemoteVault, cx: &Context<Self>) -> Div {
        let is_here = self.folder_of(vault, cx).is_some();
        let is_shared = vault.member_count.is_some_and(|count| count > 1);
        let [notes, changed] = contents(vault);
        let (icon, text) = match way_into(vault) {
            _ if is_here => (
                IconName::Laptop,
                facts([Some("On this computer".to_owned()), people(vault), changed]),
            ),
            Some(Way::Lost) => (
                IconName::Key,
                facts([people(vault), Some("Its key is lost".to_owned())]),
            ),
            Some(Way::Wait) => (
                IconName::Clock,
                "Waits until someone gives you access".to_owned(),
            ),
            Some(Way::Download) | None if !is_shared => {
                (IconName::Book, facts([people(vault), notes, changed]))
            }
            Some(Way::Download) | None => (IconName::Users, facts([people(vault), notes])),
        };
        let this = cx.weak_entity();
        let chosen = vault.clone();
        let choose = move |window: &mut Window, cx: &mut App| {
            let chosen = chosen.clone();
            this.update(cx, |this, cx| {
                if !this.is_busy {
                    this.choose(chosen, window, cx);
                }
            })
            .ok();
        };
        way(
            format!("start.vault-{}", vault.id.as_str()),
            tile(icon, TILE, !is_shared && vault.has_key, cx),
            name_of(vault),
            text,
            choose,
            cx,
        )
    }

    fn invite_line(&self, invite: &VaultInvite, cx: &Context<Self>) -> Div {
        let this = cx.weak_entity();
        let chosen = invite.clone();
        let consider = move |window: &mut Window, cx: &mut App| {
            let chosen = chosen.clone();
            this.update(cx, |this, cx| {
                if !this.is_busy {
                    this.consider(chosen, window, cx);
                }
            })
            .ok();
        };
        let inviter = who_invites(invite.inviter_name.as_deref());
        way(
            format!("start.invite-{}", invite.id),
            tile(IconName::Mail, TILE, true, cx),
            vault_name(&invite.vault_name),
            format!("{inviter}. You can {}", may(invite.role)),
            consider,
            cx,
        )
    }

    fn unconfirmed(&self, cx: &Context<Self>) -> Option<Div> {
        let email = self.unconfirmed.as_ref()?;
        let text = match self.has_asked_to_confirm {
            true => format!("The link is on its way to {email}."),
            false => format!(
                "There may be invitations for you. To see them, open the link in the email that \
                 {email} got."
            ),
        };
        let again = (!self.has_asked_to_confirm).then(|| {
            link(
                "start.confirm-again",
                "Send the link again",
                press(cx, Self::confirm_email),
            )
        });
        let links = links().children(again).child(link(
            "start.confirmed",
            "I confirmed it",
            press(cx, Self::show_vaults),
        ));
        let notice = div().mt(rems_from_px(6.)).flex().flex_col().items_center();
        Some(notice.child(note(text)).child(links.mt(rems_from_px(4.))))
    }

    fn signed_out(&self, email: &str, cx: &Context<Self>) -> Screen {
        self.ask(
            screen(
                "This computer was signed out",
                format!(
                    "Someone ended its access to {email}. Your notes are still here, and you can \
                     write. Only the sync stopped."
                ),
            ),
            Some(picture(IconName::Laptop, false, cx)),
            cx,
        )
        .child(main_button(
            "start.go",
            "Sign In Again",
            true,
            press(cx, Self::sign_in_again),
        ))
        .child(links().child(link(
            "start.without-sync",
            "Go on without sync",
            press(cx, Self::leave),
        )))
        .child(note("Was it not you? Sign in and change your password."))
    }

    fn account_deleted(&self, email: &str, cx: &Context<Self>) -> Screen {
        self.ask(
            screen(
                "This account was deleted",
                format!("{email} no longer syncs. Your notes stay on this computer."),
            ),
            Some(picture(IconName::Laptop, false, cx)),
            cx,
        )
        .child(main_button(
            "start.go",
            "Use Another Account",
            true,
            press(cx, Self::sign_in_again),
        ))
        .child(links().child(link(
            "start.without-sync",
            "Go on without sync",
            press(cx, Self::leave),
        )))
    }

    fn not_member(&self, name: &str, cx: &Context<Self>) -> Screen {
        self.ask(
            screen(
                format!("You are no longer in {name}"),
                "The server does not open this vault for you any more, so its notes do not come \
                 to this computer.",
            ),
            Some(picture(IconName::Users, false, cx)),
            cx,
        )
        .child(main_button(
            "start.go",
            "Open Another Vault",
            true,
            press(cx, Self::show_vaults),
        ))
        .child(note(
            "Is it a mistake? Ask whoever manages the vault for another invitation.",
        ))
    }

    fn vault_list(&self, cx: &Context<Self>) -> Screen {
        let Some(vaults) = &self.vaults else {
            if self.problem.is_some() {
                return self
                    .ask(
                        screen(FAILED, "The list of your vaults did not load."),
                        Some(picture(IconName::CloudOff, false, cx)),
                        cx,
                    )
                    .child(main_button(
                        "start.go",
                        "Try Again",
                        true,
                        press(cx, Self::show_vaults),
                    ));
            }
            return waiting("Your vaults", "Asking the server.".to_owned(), cx);
        };
        let is_empty = vaults.is_empty() && self.invites.is_empty();
        let words = match is_empty {
            true => screen(
                "Your account is ready",
                "It has no vaults yet. Start one here, and invite other people later.",
            ),
            false => screen(
                "Which vault do you want to open?",
                "The others stay in your account for later.",
            ),
        };
        let mut list = frame(cx);
        let vaults = vaults.iter().map(|vault| self.vault_line(vault, cx));
        let invites = self.invites.iter();
        let invites = invites.map(|invite| self.invite_line(invite, cx));
        for (index, row) in vaults.chain(invites).enumerate() {
            list = list.when(index > 0, |list| list.child(line(cx))).child(row);
        }
        let start = self.start.clone();
        let create = move |window: &mut Window, cx: &mut App| start.create_vault(window, cx);
        let start = self.start.clone();
        let choose = move |window: &mut Window, cx: &mut App| start.choose_folder(window, cx);
        let others = frame(cx)
            .when(!is_empty, |others| others.mt(rems_from_px(6.)))
            .child(way(
                "start.create",
                tile(IconName::Plus, TILE, false, cx),
                "Create a new vault",
                "Start from nothing, with the name that you want",
                create,
                cx,
            ))
            .child(line(cx))
            .child(way(
                "start.open",
                tile(IconName::Folder, TILE, false, cx),
                "Open a folder of this computer",
                "For notes and documents that you already have",
                choose,
                cx,
            ));
        let account = self.account.as_ref().map(|account| account.read(cx));
        let email = account.and_then(SyncAccount::signed_in);
        let email = email.map(|account| account.email.clone());
        let email = Label::new(email.unwrap_or_default())
            .size(LabelSize::Small)
            .tone(Tone::Secondary);
        self.ask(words, None, cx)
            .when(!is_empty, |screen| {
                let or = Label::new("Or start another one")
                    .size(LabelSize::Small)
                    .tone(Tone::Secondary);
                screen
                    .child(list)
                    .child(div().w_full().mt(rems_from_px(16.)).child(or))
            })
            .child(others)
            .children(self.unconfirmed(cx))
            .child(links().items_center().child(email).child(link(
                "start.sign-out",
                "Sign Out",
                press(cx, Self::sign_out),
            )))
            .when(self.has_vaults_here(cx), |screen| {
                screen.child(note(
                    "Signing out also stops the sync of the vaults of this account on this \
                     computer. Their files stay.",
                ))
            })
    }

    fn locked(&self, vault: &RemoteVault, cx: &Context<Self>) -> Screen {
        self.ask(
            screen(
                "Someone has to give you access",
                format!(
                    "You are a member of {} already. Its key comes by itself when the owner or an \
                     admin opens Pitaya.",
                    name_of(vault)
                ),
            ),
            Some(picture(IconName::Clock, false, cx)),
            cx,
        )
        .child(main_button(
            "start.go",
            "Open Another Vault",
            true,
            press(cx, Self::show_vaults),
        ))
        .child(note("You can close the app. The vault stays in your list."))
    }

    fn download_screen(&self, vault: &RemoteVault, folder: &Path, cx: &Context<Self>) -> Screen {
        let [notes, changed] = contents(vault);
        let about = facts([people(vault), notes, changed]);
        let bytes = vault.summary.as_ref().map(|summary| summary.content_bytes);
        let label = match self.is_busy {
            true => "Preparing",
            false => "Download and Open",
        };
        let change = press(cx, Self::choose_parent);
        self.ask(
            screen(name_of(vault), about),
            Some(picture(IconName::Download, true, cx)),
            cx,
        )
        .child(form().child(field("Save in").child(location(folder, change, cx))))
        .child(main_button(
            "start.go",
            label,
            !self.is_busy,
            press(cx, Self::download),
        ))
        .children(bytes.map(|bytes| note(format!("About {} to download", size(bytes)))))
    }

    fn arriving(&self, arrival: &Arrival, cx: &Context<Self>) -> Screen {
        let name = &arrival.name;
        let is_here = arrival.is_here() && !self.is_busy;
        let words = match is_here {
            true => screen(
                format!("{name} is here"),
                "All of it is on this computer, and it opens without the internet too.",
            ),
            false => screen(
                format!("Downloading {name}"),
                "You can open it now. The rest comes while you use it.",
            ),
        };
        let (done, pending) = (arrival.status.done, arrival.status.pending);
        let share = match (is_here, done + pending) {
            (true, _) => 1.,
            (false, 0) => 0.,
            (false, all) => done as f32 / all as f32,
        };
        let text = match (is_here, done + pending) {
            (true, _) => String::new(),
            (false, 0) => "Looking at the files".to_owned(),
            (false, all) => format!("{done} of {all} files"),
        };
        let bar = filling(share, cx)
            .w(rems_from_px(WIDTH * 0.7))
            .max_w_full()
            .mt(rems_from_px(20.));
        let label = match (self.is_busy, is_here) {
            (true, _) => "Opening",
            (false, true) => "Open Vault",
            (false, false) => "Open Now",
        };
        let problem = arrival.problem().or_else(|| self.problem.clone());
        let picture = match is_here {
            true => here(cx),
            false => falling(problem.is_none(), cx),
        };
        question(words, Some(picture), problem, cx)
            .child(bar)
            // Always a part, or the button gets another place in the row while someone presses it.
            .child(div().children((!text.is_empty()).then(|| note(text))))
            .child(main_button(
                "start.go",
                label,
                !self.is_busy,
                press(cx, Self::open_arrived),
            ))
    }

    fn protection(&self, new: &NewVault, cx: &Context<Self>) -> Screen {
        let this = cx.weak_entity();
        let choose = move |mode| {
            let this = this.clone();
            move |_: &mut Window, cx: &mut App| {
                this.update(cx, |this, cx| this.choose_mode(mode, cx)).ok();
            }
        };
        let name = new.folder.file_name().unwrap_or(new.folder.as_os_str());
        let name = name.to_string_lossy();
        self.ask(
            screen(
                "How do you want to protect it?",
                format!("“{name}” will open on your other devices too."),
            ),
            Some(picture(IconName::Lock, true, cx)),
            cx,
        )
        .child(
            div()
                .w(rems_from_px(WIDTH))
                .max_w_full()
                .mt(rems_from_px(18.))
                .child(protection(new.mode, choose, cx)),
        )
        .child(main_button(
            "start.go",
            "Continue",
            !self.is_busy,
            press(cx, Self::add_again),
        ))
        .child(links().child(link(
            "start.without-sync",
            "Start only on this computer",
            press(cx, Self::open_without_sync),
        )))
    }

    fn adding(&self, cx: &Context<Self>) -> Screen {
        if self.problem.is_none() {
            return waiting(
                "Setting up your vault",
                "It gets a place in your account.".to_owned(),
                cx,
            );
        }
        self.ask(
            screen(
                "The vault is only on this computer",
                "Its folder is ready, but your account does not have it yet.",
            ),
            Some(picture(IconName::CloudOff, false, cx)),
            cx,
        )
        .child(main_button(
            "start.go",
            "Try Again",
            true,
            press(cx, Self::add_again),
        ))
        .child(links().child(link(
            "start.without-sync",
            "Open it without sync",
            press(cx, Self::open_without_sync),
        )))
    }

    fn plan(&self, cx: &Context<Self>) -> Screen {
        let plans = cx.global::<SyncServices>().plans.clone();
        let plans = plans.map(|page| {
            main_button("start.plans", "See Plans", !self.is_busy, move |_, cx| {
                cx.open_url(&page);
            })
        });
        self.ask(
            screen(
                "Sync needs a plan",
                "Your vault can start on this computer now. With a plan, it also comes to your \
                 other devices.",
            ),
            Some(picture(IconName::Cloud, true, cx)),
            cx,
        )
        .children(plans)
        .child(
            links()
                .child(link(
                    "start.without-sync",
                    "Start only on this computer",
                    press(cx, Self::open_without_sync),
                ))
                .child(link(
                    "start.add-again",
                    "I have a plan now",
                    press(cx, Self::add_again),
                )),
        )
        .child(note("A server of your own needs no plan."))
    }
}

fn waiting(title: &'static str, text: String, cx: &App) -> Screen {
    let spinner = Spinner::new("start.waiting", title);
    question(screen(title, text), None, None, cx)
        .child(div().mt(rems_from_px(24.)).child(spinner))
        .waiting()
}

impl Render for AccountStart {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let screen = match &self.stage {
            Stage::Server { has_failed } => self.server(*has_failed, cx),
            Stage::Connecting => self.connecting(cx),
            Stage::Browser {
                shows_code,
                is_over,
                ..
            } => self.browser(*shows_code, *is_over, cx),
            Stage::Invitation => self.invitation(cx),
            Stage::Invited => self.invited_screen(cx),
            Stage::Refused(refusal) => self.refused(*refusal, cx),
            Stage::Unlock => self.unlock_screen(cx),
            Stage::SignedOut(email) => self.signed_out(email, cx),
            Stage::AccountDeleted(email) => self.account_deleted(email, cx),
            Stage::NotMember(name) => self.not_member(name, cx),
            Stage::NewKey { is_saved } => self.new_key(*is_saved, cx),
            Stage::Joined(vault) => self.joined(vault, cx),
            Stage::Vaults => self.vault_list(cx),
            Stage::Waiting(vault) => self.locked(vault, cx),
            Stage::Download { vault, folder } => self.download_screen(vault, folder, cx),
            Stage::Arriving(arrival) => self.arriving(arrival, cx),
            Stage::Protection(new) => self.protection(new, cx),
            Stage::Adding(_) => self.adding(cx),
            Stage::Plan(_) => self.plan(cx),
        };
        screen.arrive(self.step)
    }
}
