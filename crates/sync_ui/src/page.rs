use gpui::{
    AnyElement, App, AppContext, ClipboardItem, Context, Entity, InteractiveElement, IntoElement,
    ParentElement, Render, SharedString, Styled, Subscription, Task, WeakEntity, Window, div,
};
use language::{Text, tr};
use settings::Entry;
use settings_ui::{
    PageGroup, SettingsPage, SettingsPages, SettingsRow, SettingsSection, SettingsSummary,
    VaultConfig, has_command, open_settings, run_command,
};
use sync::{SyncPreferences, wire::SubscriptionBlock};
use sync_engine::{
    Resolution,
    link::{Link, Server},
};
use ui::{IconName, Label, ProgressBar, Spinner, Switch, Tone, rems_from_px};
use vault::VaultPath;
use workspace::Workspace;

use crate::{
    AccountState, ConflictView, SyncAccount, SyncServices, VaultSync,
    conflict_view::confirm_theirs,
    excluded,
    form::{button, confirm},
    protection_dialog::{ProtectionDialog, mode_name},
    sentence,
    setup::{Goal, SyncSetup, server_name},
    space::SpaceView,
    unlock::open_keys,
};

pub(crate) const PAGE: &str = "sync";
pub(crate) const CONTENT_PAGE: &str = "sync.content";
const SERVER_PAGE: &str = "sync.server";
const SERVER_NOTE: Text =
    tr!("A server of your own works in the same way. Only the address changes.");
const WAITING_FILES: usize = 20;

/// Which of the pages about sync a [`SyncPage`] is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncPart {
    Overview,
    /// Which files sync.
    Content,
    Server,
}

pub(crate) fn register(cx: &mut App) {
    let page = |id, title, icon, part| {
        SettingsPage::for_vault(id, title, icon, move |config, _, cx| {
            let config = config.clone();
            cx.new(|cx| SyncPage::new(part, &config, cx))
        })
    };
    let overview = page(PAGE, tr!("Overview"), IconName::Reload, SyncPart::Overview)
        .heading(tr!("Sync"))
        .group(PageGroup::Sync, 0)
        .entries(|_| {
            vec![Entry::new(
                "sync.on",
                tr!("Overview"),
                tr!("Sync This Vault"),
                Some(tr!("Keeps the notes of your devices the same")),
                &[
                    tr!("account"),
                    tr!("sign in"),
                    tr!("conflict"),
                    tr!("log"),
                    tr!("space"),
                    tr!("storage"),
                    tr!("clean up"),
                ],
            )]
        });
    let content = page(
        CONTENT_PAGE,
        tr!("What Syncs"),
        IconName::Sliders,
        SyncPart::Content,
    )
    .group(PageGroup::Sync, 1)
    .entries(|_| {
        vec![
            Entry::new(
                "sync.images",
                tr!("Files"),
                tr!("Images"),
                None,
                &[tr!("pictures"), tr!("attachments")],
            ),
            Entry::new(
                "sync.excluded",
                tr!("Excluded from Sync"),
                tr!("Exclude"),
                None,
                &[tr!("ignore"), tr!("folder"), tr!("pattern")],
            ),
        ]
    });
    let server = page(
        SERVER_PAGE,
        tr!("Own Server"),
        IconName::Server,
        SyncPart::Server,
    )
    .group(PageGroup::Sync, 3)
    .entries(|_| {
        vec![Entry::new(
            "sync.server",
            tr!("Server"),
            tr!("Server"),
            None,
            &[tr!("self-hosted"), tr!("address"), tr!("official")],
        )]
    });
    SettingsPages::register([overview, content, server], cx);
}

/// One of the pages about the sync of a vault.
pub struct SyncPage {
    part: SyncPart,
    /// A strong handle would keep the vault open.
    sync: WeakEntity<VaultSync>,
    vault_name: String,
    vault_problem: Option<SharedString>,
    /// Whether the message for the owner of a full vault is in the clipboard.
    has_copied: bool,
    _changes: Option<Subscription>,
}

impl SyncPage {
    pub fn new(part: SyncPart, config: &Entity<VaultConfig>, cx: &mut Context<Self>) -> Self {
        let sync = VaultSync::of_config(config, cx);
        let weak = sync
            .as_ref()
            .map_or_else(WeakEntity::new_invalid, Entity::downgrade);
        if let Some(sync) = &sync {
            Self::follow(sync, cx);
        }
        Self {
            part,
            sync: weak,
            vault_name: sync
                .as_ref()
                .map(|sync| sync.read(cx).vault_name())
                .unwrap_or_default(),
            vault_problem: None,
            has_copied: false,
            _changes: sync.map(|sync| cx.observe(&sync, |_, sync, cx| Self::follow(&sync, cx))),
        }
    }

    fn follow(sync: &Entity<VaultSync>, cx: &mut Context<Self>) {
        cx.notify();
        let account = sync.read(cx).account().cloned();
        if let Some(account) = &account {
            account.update(cx, SyncAccount::load);
        }
    }

    fn set_up(&mut self, goal: Goal, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(sync) = self.sync.upgrade() {
            SyncSetup::open(goal, &sync, window, cx);
        }
    }

    fn name_server(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(sync) = self.sync.upgrade() {
            SyncSetup::open_at_server(&sync, window, cx);
        }
    }

    fn account(&self, cx: &App) -> Option<Entity<SyncAccount>> {
        self.sync.upgrade()?.read(cx).account().cloned()
    }

    fn update_sync(
        &self,
        cx: &mut App,
        update: impl FnOnce(&mut VaultSync, &mut Context<VaultSync>),
    ) {
        if let Some(sync) = self.sync.upgrade() {
            sync.update(cx, update);
        }
    }

    /// Something that a press on the page does.
    fn press(
        cx: &Context<Self>,
        act: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> impl Fn(&mut Window, &mut App) + 'static {
        let this = cx.weak_entity();
        move |window, cx| {
            this.update(cx, |this, cx| act(this, window, cx)).ok();
        }
    }

    fn follow_vault_work(
        &mut self,
        work: Option<Task<Result<(), SharedString>>>,
        cx: &mut Context<Self>,
    ) {
        let Some(work) = work else {
            return;
        };
        self.vault_problem = None;
        cx.spawn(async move |this, cx| {
            let result = work.await;
            this.update(cx, |this, cx| {
                this.vault_problem = result.err();
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn unlink(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let answer = confirm(
            tr!("Stop syncing this vault?"),
            tr!("Every file stays, here and on the server. You can connect them again later."),
            tr!("Disconnect"),
            window,
            cx,
        );
        cx.spawn(async move |this, cx| {
            if answer.await {
                this.update(cx, |this, cx| this.update_sync(cx, VaultSync::unlink))
                    .ok();
            }
        })
        .detach();
    }

    fn keep_theirs(&mut self, note: VaultPath, window: &mut Window, cx: &mut Context<Self>) {
        let answer = confirm_theirs(&note, window, cx);
        cx.spawn(async move |this, cx| {
            if answer.await {
                this.update(cx, |this, cx| {
                    this.decide(note, Resolution::KeepRemote, cx);
                })
                .ok();
            }
        })
        .detach();
    }

    /// Shows both versions in the window of the vault.
    fn compare(&self, note: VaultPath, cx: &mut Context<Self>) {
        let show = |workspace: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>| {
            ConflictView::open(Some(&note), workspace, window, cx);
        };
        if let Some(sync) = self.sync.upgrade() {
            VaultSync::show_in_window(&sync, show, cx);
        }
    }

    fn decide(&mut self, note: VaultPath, resolution: Resolution, cx: &mut Context<Self>) {
        let sync = self.sync.upgrade();
        let work = sync.map(|sync| sync.update(cx, |sync, cx| sync.resolve(note, resolution, cx)));
        self.follow_vault_work(work, cx);
    }

    /// Only the official server has plans, so nothing here is about a server of one's own.
    fn plan_section(sync: &VaultSync, link: &Link, cx: &App) -> Option<SettingsSection> {
        let block = sync
            .plan_block()
            .filter(|_| link.server == Server::Official)?;
        let (title, description) = match block {
            SubscriptionBlock::Required => (
                tr!("Sync Needs a Plan"),
                tr!("The account has no plan for this server. Your notes stay on this computer."),
            ),
            SubscriptionBlock::Expired => (
                tr!("Your Plan Has Expired"),
                tr!("Nothing syncs until you renew it. Your notes stay on this computer."),
            ),
        };
        let plans = cx.global::<SyncServices>().plans.clone().map(|page| {
            let open = move |_: &mut Window, cx: &mut App| cx.open_url(&page);
            button("sync.plans", tr!("See Plans"), true, false, open)
        });
        let row = SettingsRow::new("sync.plan", title)
            .description(description)
            .children(plans);
        Some(SettingsSection::new(tr!("Plan")).child(row).footer(tr!(
            "After you choose a plan, press Sync Now or turn on sync again. A server of your own \
             needs no plan."
        )))
    }

    /// What the person has to do for the vault to sync, or nothing but a look at once.
    fn vault_action(&self, sync: &VaultSync, cx: &Context<Self>) -> gpui::Div {
        let account = sync.account().map(|account| account.read(cx).state());
        if account == Some(&AccountState::SignedOut) {
            let sign_in = Self::press(cx, |this, window, cx| {
                this.set_up(Goal::SignIn, window, cx);
            });
            return button("sync.set-up", tr!("Sign In…"), true, false, sign_in);
        }
        if sync.needs_password() {
            let unlock = Self::press(cx, |this, window, cx| {
                if let Some(account) = this.account(cx) {
                    open_keys(&account, window, cx).detach();
                }
            });
            return button(
                "sync.open-keys",
                tr!("Enter Password…"),
                true,
                false,
                unlock,
            );
        }
        if sync.is_full() {
            return self.space_action(sync, cx);
        }
        let sync_now = Self::press(cx, |this, _, cx| {
            this.update_sync(cx, VaultSync::sync_now);
        });
        button("sync.now", tr!("Sync Now"), false, !sync.is_on(), sync_now)
    }

    /// What helps when the vault is full: more space, which only its owner can make.
    fn space_action(&self, sync: &VaultSync, cx: &Context<Self>) -> gpui::Div {
        if sync.owner_of_space().is_none() {
            let look = Self::press(cx, Self::show_space);
            return button("sync.free-space", tr!("Free Up Space…"), true, false, look);
        }
        let message = tr!(
            "The vault {vault_name} has no space left on the server, so new changes do not sync. \
             Can you free up some space? In Pitaya, open Settings, then Sync, then What Takes Up \
             Space.",
            vault_name = self.vault_name
        );
        let copy = Self::press(cx, move |this, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(message.clone()));
            this.has_copied = true;
            cx.notify();
        });
        let label = match self.has_copied {
            true => tr!("Message Copied"),
            false => tr!("Copy Message"),
        };
        button("sync.ask-for-space", label, false, false, copy)
    }

    fn show_space(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(sync) = self.sync.upgrade() {
            SpaceView::open(&sync, window, cx);
        }
    }

    fn show_protection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(sync) = self.sync.upgrade() {
            ProtectionDialog::open(&sync, window, cx);
        }
    }

    fn protection_row(sync: &VaultSync, cx: &Context<Self>) -> Option<SettingsRow> {
        let mode = sync.overview()?.encryption_mode?;
        let row = SettingsRow::new("sync.protection-row", tr!("Protection"))
            .icon(IconName::Lock)
            .child(Label::new(mode_name(mode)).tone(Tone::Secondary));
        Some(match sync.can_change_protection() {
            true => row.on_open(Self::press(cx, Self::show_protection)),
            false => row,
        })
    }

    /// The vault that a new one took the place of, which only the person may delete.
    fn replaced_section(sync: &VaultSync) -> Option<SettingsSection> {
        let name = sync.replaced()?;
        let open = |_: &mut Window, cx: &mut App| {
            cx.defer(|cx| open_settings(Some(settings::Page::Vaults.id()), cx));
        };
        let row = SettingsRow::new("sync.replaced", tr!("“{name}” is still on the server"))
            .icon(IconName::Cloud)
            .description(tr!("What syncs from this computer is in the new vault now"))
            .child(button(
                "sync.see-replaced",
                tr!("Open Vaults"),
                false,
                false,
                open,
            ));
        Some(
            SettingsSection::new(tr!("Earlier Vault"))
                .child(row)
                .footer(tr!(
                    "Before you delete it, connect your other computers to the new vault. Its \
                     earlier versions, and files that are not on this computer, go with it."
                )),
        )
    }

    fn off_summary(&self, cx: &Context<Self>) -> SettingsSummary {
        let turn_on = Self::press(cx, |this, window, cx| {
            this.set_up(Goal::TurnOn, window, cx);
        });
        SettingsSummary::new(
            tr!(
                "{vault_name} Is Only on This Computer",
                vault_name = self.vault_name
            ),
            tr!("Turn on sync to open the same notes on your other devices."),
        )
        .icon(IconName::CloudOff)
        .child(button(
            "sync.set-up",
            tr!("Turn On Sync…"),
            true,
            false,
            turn_on,
        ))
    }

    fn vault_section(&self, sync: &VaultSync, cx: &Context<Self>) -> gpui::Div {
        let this = cx.weak_entity();
        let switch =
            Switch::new("sync.on-switch", tr!("Sync This Vault"), sync.is_on()).hide_label();
        let switch = switch.on_toggle(move |is_on, _, cx| {
            this.update(cx, |this, cx| {
                this.update_sync(cx, |sync, cx| sync.set_on(is_on, cx));
            })
            .ok();
        });
        let switch = div()
            .debug_selector(|| "sync.on-switch".to_owned())
            .child(switch);
        let summary = sync.summary();
        let icon = summary.as_ref().and_then(|summary| summary.icon);
        let title = summary
            .as_ref()
            .map_or_else(|| tr!("Sync").into(), |summary| summary.text.clone());
        let server = server_name(sync);
        let detail = summary.as_ref().and_then(|summary| summary.detail.clone());
        let hint = summary.as_ref().and_then(|summary| summary.hint.clone());
        let detail = detail.or_else(|| match (hint, sync.last_synced()) {
            (Some(hint), Some(synced)) => Some(format!("{hint} {synced}.").into()),
            (hint, synced) => hint.or(synced),
        });
        let state = SettingsSummary::new(title, detail.unwrap_or(server))
            .icon(icon.unwrap_or(IconName::CloudCheck))
            .children(summary.and_then(|summary| {
                let working = summary.is_working;
                match summary.progress {
                    Some(share) => {
                        let bar = ProgressBar::new("sync.progress", summary.text, share);
                        Some(div().w(rems_from_px(120.)).child(bar).into_any_element())
                    }
                    None => working
                        .then(|| Spinner::new("sync.working", summary.text).into_any_element()),
                }
            }))
            .child(self.vault_action(sync, cx));
        let switch = SettingsSection::untitled().child(
            SettingsRow::new("sync.on", tr!("Sync This Vault"))
                .problem(sync.other_folder_text())
                .child(switch),
        );
        group([state.into_any_element(), switch.into_any_element()])
    }

    fn connection_section(&self, sync: &VaultSync, cx: &Context<Self>) -> SettingsSection {
        let unlink = Self::press(cx, Self::unlink);
        let vault = SettingsRow::new("sync.unlink-row", self.vault_name.clone())
            .icon(IconName::Box)
            .problem(self.vault_problem.clone())
            .child(button(
                "sync.unlink",
                tr!("Disconnect…"),
                false,
                false,
                unlink,
            ));
        let account = sync.account().and_then(|account| {
            let account = account.read(cx).signed_in()?;
            Some(account.email.clone())
        });
        let vault = match account {
            Some(email) => vault.description(email),
            None => vault,
        };
        let server = SettingsRow::new("sync.server-row", tr!("Server"))
            .icon(IconName::Server)
            .child(Label::new(server_name(sync)).tone(Tone::Secondary))
            .on_open(|_, cx| cx.defer(|cx| open_settings(Some(SERVER_PAGE), cx)));
        let space = (sync.is_own() && sync.is_running()).then(|| {
            SettingsRow::new("sync.space-row", tr!("What Takes Up Space"))
                .icon(IconName::Database)
                .on_open(Self::press(cx, Self::show_space))
        });
        SettingsSection::new(tr!("Vault on the Server"))
            .child(vault)
            .child(server)
            .children(Self::protection_row(sync, cx))
            .children(space)
    }

    fn conflict_section(notes: &[VaultPath], cx: &Context<Self>) -> Option<SettingsSection> {
        if notes.is_empty() {
            return None;
        }
        type Act = fn(&mut SyncPage, VaultPath, &mut Window, &mut Context<SyncPage>);
        let actions: [(&str, Text, Act); 3] = [
            ("compare", tr!("Compare…"), |this, note, _, cx| {
                this.compare(note, cx)
            }),
            ("keep-mine", tr!("Keep Mine"), |this, note, _, cx| {
                this.decide(note, Resolution::KeepLocal, cx);
            }),
            ("keep-theirs", tr!("Keep Theirs…"), Self::keep_theirs),
        ];
        let rows = notes.iter().map(|note| {
            let buttons = actions.map(|(id, label, act)| {
                let id = format!("sync.{id}-{note}");
                let note = note.clone();
                let press = Self::press(cx, move |this, window, cx| {
                    act(this, note.clone(), window, cx);
                });
                button(id, label, false, false, press)
            });
            let id = format!("sync.conflict-{note}");
            SettingsRow::new(id, note.as_str().to_owned()).children(buttons)
        });
        Some(
            SettingsSection::new(tr!("Needs Your Decision"))
                .children(rows)
                .footer(tr!(
                    "These notes changed here and on another device in the same place. Both \
                     versions are in the note. You can also edit it until it is right and then \
                     keep yours."
                )),
        )
    }

    /// What one of the sides still lacks while sync stands still.
    fn held_up_section(sync: &VaultSync) -> Option<SettingsSection> {
        let (files, count) = sync.held_up();
        let rows = files
            .iter()
            .map(|path| SettingsRow::new(format!("sync.held-up-{path}"), file_label(path)));
        let section = SettingsSection::new(tr!("Waiting to Sync")).children(rows);
        (count > 0).then(|| match count - files.len() {
            0 => section,
            more => section.footer(tr!("And {more} more")),
        })
    }

    fn waiting_section(sync: &VaultSync) -> Option<SettingsSection> {
        let files = &sync.status().waiting;
        let rows = files.iter().take(WAITING_FILES).map(|file| {
            SettingsRow::new(
                format!("sync.waiting-{}", file.path),
                file_label(&file.path),
            )
            .description(sentence(&file.reason))
        });
        let more = files.len().saturating_sub(WAITING_FILES);
        let section = SettingsSection::new(tr!("Cannot Sync")).children(rows);
        (!files.is_empty()).then(|| {
            if more > 0 {
                section.footer(tr!("And {more} more"))
            } else {
                section
            }
        })
    }

    fn preferences(
        &self,
        sync: &Entity<VaultSync>,
        preferences: &SyncPreferences,
        cx: &App,
    ) -> gpui::Div {
        type Change = fn(&mut SyncPreferences, bool);
        let row = |id: &'static str, label: Text, icon, is_on, change: Change| {
            let sync = self.sync.clone();
            let preferences = preferences.clone();
            let switch =
                Switch::new(SharedString::from(format!("{id}-switch")), label, is_on).hide_label();
            let switch = switch.on_toggle(move |is_on, _, cx| {
                let mut preferences = preferences.clone();
                change(&mut preferences, is_on);
                sync.update(cx, |sync, cx| sync.set_preferences(preferences, cx))
                    .ok();
            });
            SettingsRow::new(id, label).icon(icon).child(switch)
        };
        let files = SettingsSection::new(tr!("Files"))
            .child(row(
                "sync.images",
                tr!("Images"),
                IconName::Image,
                !preferences.ignore_images,
                |all, is_on| all.ignore_images = !is_on,
            ))
            .footer(tr!("Notes sync unless you exclude them."));
        let app = SettingsSection::new(tr!("App"))
            .child(row(
                "sync.settings",
                tr!("Settings"),
                IconName::Settings,
                preferences.sync_settings,
                |all, is_on| all.sync_settings = is_on,
            ))
            .child(row(
                "sync.hotkeys",
                tr!("Keyboard Shortcuts"),
                IconName::Keyboard,
                preferences.sync_hotkeys,
                |all, is_on| all.sync_hotkeys = is_on,
            ))
            .child(row(
                "sync.workspace",
                tr!("Open Tabs and Layout"),
                IconName::Window,
                preferences.sync_workspace,
                |all, is_on| all.sync_workspace = is_on,
            ))
            .child(row(
                "sync.bookmarks",
                tr!("Bookmarks"),
                IconName::Bookmark,
                preferences.sync_bookmarks,
                |all, is_on| all.sync_bookmarks = is_on,
            ));
        group([
            files.into_any_element(),
            app.into_any_element(),
            excluded::section(sync, cx).into_any_element(),
        ])
    }

    fn history_section(cx: &App) -> SettingsSection {
        const PLACES: [(&str, Text, IconName); 3] = [
            ("sync.log", tr!("Sync Log"), IconName::ListChecklist),
            (
                "sync.show-version-history",
                tr!("Earlier Versions of the Open Note"),
                IconName::History,
            ),
            ("sync.open-deleted", tr!("Deleted Notes"), IconName::Trash),
        ];
        let places = PLACES.into_iter().filter(|(id, ..)| has_command(id, cx));
        SettingsSection::new(tr!("History")).children(places.map(|(id, label, icon)| {
            SettingsRow::new(id, label)
                .icon(icon)
                .on_open(move |_, cx| run_command(id, cx))
        }))
    }

    fn render_server(sync: &VaultSync, cx: &Context<Self>) -> gpui::Div {
        let page = group([]);
        if !sync.is_linked() {
            let change = Self::press(cx, Self::name_server);
            let row = SettingsRow::new("sync.server", server_name(sync))
                .icon(IconName::Server)
                .description(tr!(
                    "The server that this vault syncs with once you turn on sync"
                ))
                .child(button(
                    "sync.change-server",
                    tr!("Change…"),
                    false,
                    false,
                    change,
                ));
            return page.child(
                SettingsSection::new(tr!("Server"))
                    .child(row)
                    .footer(SERVER_NOTE),
            );
        }
        let row = SettingsRow::new("sync.server", server_name(sync))
            .icon(IconName::Server)
            .description(tr!(
                "To use another one, disconnect this vault in Sync first."
            ));
        page.child(
            SettingsSection::new(tr!("Server"))
                .child(row)
                .footer(SERVER_NOTE),
        )
    }

    fn render_overview(&self, sync: &VaultSync, link: &Link, cx: &Context<Self>) -> gpui::Div {
        let page = group([]);
        if !sync.is_linked() {
            return page
                .child(self.off_summary(cx))
                .children(Self::plan_section(sync, link, cx));
        }
        page.child(self.vault_section(sync, cx))
            .children(Self::plan_section(sync, link, cx))
            .children(Self::replaced_section(sync))
            .children(Self::conflict_section(sync.conflicts(), cx))
            .children(Self::waiting_section(sync))
            .children(Self::held_up_section(sync))
            .child(self.connection_section(sync, cx))
            .child(Self::history_section(cx))
    }
}

fn file_label(path: &str) -> String {
    let note = path.strip_prefix(".pitaya/comments/");
    let note = note.and_then(|note| note.strip_suffix(".json"));
    note.map_or_else(|| path.to_owned(), |note| tr!("Comments on {note}"))
}

fn group(sections: impl IntoIterator<Item = AnyElement>) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .gap(rems_from_px(20.))
        .children(sections)
}

impl Render for SyncPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page = group([]);
        let Some(entity) = self.sync.upgrade() else {
            return page;
        };
        let sync = entity.read(cx);
        let Some(link) = sync.link() else {
            return page.children(sync.summary().map(|summary| {
                SettingsSection::untitled()
                    .child(SettingsRow::new("sync.state", tr!("Sync")).problem(Some(summary.text)))
            }));
        };
        match self.part {
            SyncPart::Overview => self.render_overview(sync, link, cx),
            SyncPart::Server => Self::render_server(sync, cx),
            SyncPart::Content if sync.is_linked() => {
                self.preferences(&entity, &link.preferences, cx)
            }
            SyncPart::Content => {
                let open = |_: &mut Window, cx: &mut App| {
                    cx.defer(|cx| open_settings(Some(PAGE), cx));
                };
                let summary = SettingsSummary::new(
                    tr!("This Vault Does Not Sync Yet"),
                    tr!("Turn on sync to choose what goes to your other devices."),
                );
                let open = button("sync.open", tr!("Open Sync"), false, false, open);
                page.child(summary.icon(IconName::CloudOff).child(open))
            }
        }
    }
}
