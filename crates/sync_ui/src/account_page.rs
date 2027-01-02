use std::sync::Arc;

use gpui::{
    AnyElement, App, AppContext, Context, Div, Entity, Image, ImageFormat, InteractiveElement,
    IntoElement, ParentElement, Render, SharedString, Styled, Subscription, Task, WeakEntity,
    Window, div, px,
};
use language::{Text, tr};
use settings::Entry;
use settings_ui::{
    PageGroup, SettingsPage, SettingsPages, SettingsRow, SettingsSection, SettingsSummary,
    VaultConfig,
};
use sync::{
    UserId,
    wire::{Capabilities, Plan, Profile, Quota, Usage},
};
use sync_client::{Account, Client, ServerUrl};
use sync_engine::link::Server;
use ui::{IconName, Label, LabelSize, ProgressBar, ThemeContext, ThemeFont, Tone, rems_from_px};

use crate::{
    AccountState, SyncAccount, SyncServices, VaultSync,
    account_choice::{AccountDialog, account_choice},
    form::{button, buttons, face, space},
    sentence,
    setup::{Goal, SyncSetup},
    unlock::open_keys,
};

pub(crate) const PAGE: &str = "account";
/// The share of a limit from which it stands out.
const NEARLY_FULL: f32 = 0.85;

pub(crate) fn register(cx: &mut App) {
    let entry = |id: &str, label: Text, keywords: &[Text]| {
        Entry::new(id, tr!("Account"), label, None, keywords)
    };
    let account = SettingsPage::for_vault(
        PAGE,
        tr!("Account"),
        IconName::User,
        |config, window, cx| {
            let config = config.clone();
            cx.new(|cx| AccountPage::new(&config, window, cx))
        },
    )
    .group(PageGroup::App, 0)
    .entries(move |_| {
        vec![
            entry(
                "sync.account",
                tr!("Account"),
                &[
                    tr!("sign in"),
                    tr!("profile"),
                    tr!("name"),
                    tr!("email"),
                    tr!("photo"),
                    tr!("password"),
                    tr!("forgot"),
                    tr!("recovery key"),
                    tr!("devices"),
                ],
            ),
            entry(
                "sync.plan",
                tr!("Plan"),
                &[
                    tr!("dragon"),
                    tr!("free"),
                    tr!("storage"),
                    tr!("space"),
                    tr!("limit"),
                ],
            ),
            entry(
                "sync.code",
                tr!("Security Code"),
                &[tr!("fingerprint"), tr!("verify")],
            ),
            entry("sync.sign-out-row", tr!("Sign Out"), &[tr!("log out")]),
        ]
    });
    SettingsPages::register([account], cx);
}

struct Photo {
    path: String,
    image: Arc<Image>,
}

/// What the server says about the person.
struct About {
    profile: Profile,
    photo: Option<Photo>,
    server: Capabilities,
    /// Nothing on a server without plans.
    usage: Option<Usage>,
}

impl About {
    fn read(client: &Client, shown: Option<Photo>) -> sync_client::Result<Self> {
        let profile = client.profile()?;
        let server = client.capabilities()?;
        let usage = client.usage().unwrap_or_else(|error| {
            log::warn!("cannot read the plan of the account: {error}");
            None
        });
        let photo = profile.photo.clone().and_then(|path| {
            let shown = shown.filter(|photo| photo.path == path);
            shown.or_else(|| {
                let image = read_photo(client, &path)?;
                Some(Photo { path, image })
            })
        });
        Ok(Self {
            profile,
            server,
            photo,
            usage,
        })
    }

    fn is_email_unconfirmed(&self) -> bool {
        self.server.confirms_email && !self.profile.is_email_confirmed
    }
}

/// The photo of someone, from the path that the server names.
pub fn read_photo(client: &Client, path: &str) -> Option<Arc<Image>> {
    let bytes = client.photo(path);
    let bytes = bytes
        .inspect_err(|error| log::warn!("cannot read the photo of an account: {error}"))
        .ok()?;
    Some(Arc::new(Image::from_bytes(ImageFormat::Jpeg, bytes)))
}

/// Who is signed in on the server of the vault, and the plan. The rest of the account is on a page
/// of the server.
pub struct AccountPage {
    /// A strong handle would keep the vault open.
    sync: WeakEntity<VaultSync>,
    /// The account that the person wants to see, instead of the one of the vault.
    chosen: Option<Entity<SyncAccount>>,
    followed: Vec<(Entity<SyncAccount>, Subscription)>,
    /// Whose account the page shows. Everything below is about them.
    person: Option<(ServerUrl, UserId)>,
    about: Option<About>,
    about_problem: Option<SharedString>,
    /// Nothing before the server said that the email is not confirmed and the person asked.
    link_note: Option<Result<SharedString, SharedString>>,
    account_problem: Option<SharedString>,
    /// Whether the person went to a page in the browser that can change what shows here.
    is_in_browser: bool,
    reading: Task<()>,
    sending_link: Option<Task<()>>,
    opening_page: Option<Task<()>>,
    page_problem: Option<SharedString>,
    _subscriptions: Vec<Subscription>,
}

impl AccountPage {
    pub fn new(config: &Entity<VaultConfig>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let sync = VaultSync::of_config(config, cx);
        let mut subscriptions = vec![cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() && this.may_have_changed() {
                this.read(cx);
            }
        })];
        if let Some(sync) = &sync {
            subscriptions.push(cx.observe(sync, |this, sync, cx| this.follow(&sync, cx)));
        }
        let mut this = Self {
            sync: sync
                .as_ref()
                .map_or_else(WeakEntity::new_invalid, Entity::downgrade),
            chosen: None,
            followed: Vec::new(),
            person: None,
            about: None,
            about_problem: None,
            link_note: None,
            account_problem: None,
            is_in_browser: false,
            reading: Task::ready(()),
            sending_link: None,
            opening_page: None,
            page_problem: None,
            _subscriptions: subscriptions,
        };
        if let Some(sync) = sync {
            this.follow(&sync, cx);
        }
        this
    }

    /// The account that the page is about: what the person chose, or else that of the vault. When
    /// nobody is signed in to that one, it is one that someone is signed in to.
    fn account(&self, cx: &App) -> Option<Entity<SyncAccount>> {
        let own = self.sync.upgrade()?.read(cx).account()?.clone();
        let all = SyncAccount::all_on(own.read(cx).server(), cx);
        let chosen = self.chosen.as_ref().filter(|chosen| all.contains(chosen));
        Some(match (chosen, all.first()) {
            (Some(chosen), _) => chosen.clone(),
            (None, Some(first)) if !all.contains(&own) => first.clone(),
            _ => own,
        })
    }

    fn choose(&mut self, account: &Entity<SyncAccount>, cx: &mut Context<Self>) {
        self.chosen = Some(account.clone());
        if let Some(sync) = self.sync.upgrade() {
            self.follow(&sync, cx);
        }
    }

    /// Hears of every account of the server of the vault.
    fn follow_accounts(&mut self, sync: &Entity<VaultSync>, cx: &mut Context<Self>) {
        let Some(own) = sync.read(cx).account().cloned() else {
            self.followed.clear();
            return;
        };
        let server = own.read(cx).server().clone();
        let first = SyncAccount::on(&server, cx);
        let accounts = [own, first]
            .into_iter()
            .chain(SyncAccount::all_on(&server, cx));
        let accounts: Vec<_> = accounts.chain(self.chosen.clone()).collect();
        self.followed
            .retain(|(account, _)| accounts.contains(account));
        for account in accounts {
            if self.followed.iter().any(|(known, _)| *known == account) {
                continue;
            }
            account.update(cx, SyncAccount::load);
            let changes = cx.observe(&account, |this, _, cx| {
                if let Some(sync) = this.sync.upgrade() {
                    this.follow(&sync, cx);
                }
            });
            self.followed.push((account, changes));
        }
    }

    fn follow(&mut self, sync: &Entity<VaultSync>, cx: &mut Context<Self>) {
        cx.notify();
        self.follow_accounts(sync, cx);
        let account = self.account(cx);
        let person = account.as_ref().and_then(|account| {
            let account = account.read(cx);
            let user = account.signed_in()?.user_id.clone();
            Some((account.server().clone(), user))
        });
        if person == self.person {
            return;
        }
        self.about = None;
        self.about_problem = None;
        self.link_note = None;
        self.page_problem = None;
        self.is_in_browser = false;
        self.person = person;
        if self.person.is_none() {
            self.reading = Task::ready(());
            return;
        }
        self.account_problem = None;
        self.read(cx);
    }

    fn may_have_changed(&self) -> bool {
        self.is_in_browser || self.about.as_ref().is_some_and(About::is_email_unconfirmed)
    }

    fn read(&mut self, cx: &mut Context<Self>) {
        let Some(account) = self.account(cx) else {
            return;
        };
        self.about_problem = None;
        let shown = self.about.as_ref().and_then(|about| {
            let photo = about.photo.as_ref()?;
            Some(Photo {
                path: photo.path.clone(),
                image: Arc::clone(&photo.image),
            })
        });
        let answer = account.update(cx, |account, cx| {
            account.ask_profile(move |client| About::read(client, shown), cx)
        });
        self.reading = cx.spawn(async move |this, cx| {
            let answer = answer.await;
            this.update(cx, |this, cx| {
                match answer {
                    Ok(about) => this.about = Some(about),
                    Err(error) => this.about_problem = Some(sentence(&error)),
                }
                cx.notify();
            })
            .ok();
        });
        cx.notify();
    }

    fn open_page(&mut self, page: &SharedString, cx: &mut Context<Self>) {
        self.is_in_browser = true;
        cx.open_url(page);
    }

    fn send_link_again(&mut self, cx: &mut Context<Self>) {
        let Some(account) = self.account(cx) else {
            return;
        };
        let client = account.read(cx).client().clone();
        let sent = cx.background_spawn(async move { client.confirm_email_again() });
        self.link_note = None;
        self.sending_link = Some(cx.spawn(async move |this, cx| {
            let sent = sent.await;
            this.update(cx, |this, cx| {
                this.sending_link = None;
                this.link_note = Some(match sent {
                    Ok(()) => Ok(tr!("The link is on its way").into()),
                    Err(error) => Err(sentence(&error)),
                });
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    fn follow_account_work(&mut self, work: Task<sync_client::Result<()>>, cx: &mut Context<Self>) {
        self.account_problem = None;
        cx.spawn(async move |this, cx| {
            let result = work.await;
            this.update(cx, |this, cx| {
                this.account_problem = result.err().map(|error| sentence(&error));
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn sign_out(&mut self, cx: &mut Context<Self>) {
        if let Some(account) = self.account(cx) {
            let work = account.update(cx, SyncAccount::sign_out);
            self.follow_account_work(work, cx);
        }
    }

    fn manage(&mut self, cx: &mut Context<Self>) {
        let Some(account) = self.account(cx) else {
            return;
        };
        self.is_in_browser = true;
        self.page_problem = None;
        let opened = account.update(cx, |account, cx| {
            account.open_page(Client::account_page, cx)
        });
        self.opening_page = Some(cx.spawn(async move |this, cx| {
            let opened = opened.await;
            this.update(cx, |this, cx| {
                this.opening_page = None;
                this.page_problem = opened.err().map(|error| sentence(&error));
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    /// Opens the dialog that waits with a new recovery key.
    fn show_new_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(account) = self.account(cx) {
            open_keys(&account, window, cx).detach();
        }
    }

    fn press(
        cx: &Context<Self>,
        act: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> impl Fn(&mut Window, &mut App) + 'static {
        let this = cx.weak_entity();
        move |window, cx| {
            this.update(cx, |this, cx| act(this, window, cx)).ok();
        }
    }

    /// A button for a page of the official server, where there is one.
    fn page_button(
        id: &'static str,
        label: Text,
        is_primary: bool,
        page: Option<SharedString>,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let page = page?;
        let open = Self::press(cx, move |this, _, cx| this.open_page(&page, cx));
        Some(button(id, label, is_primary, false, open))
    }

    /// The vault of the page may need more than a sign-in, such as the password of its keys.
    fn sign_in(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(sync) = self.sync.upgrade() else {
            return;
        };
        let own = sync.read(cx).account().cloned();
        let account = self.account(cx);
        match account.filter(|account| Some(account) != own.as_ref()) {
            Some(account) => Self::open_sign_in(account, false, window, cx),
            None => SyncSetup::open(Goal::SignIn, &sync, window, cx),
        }
    }

    fn open_sign_in(
        account: Entity<SyncAccount>,
        is_another: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let this = cx.weak_entity();
        let done = move |account: &Entity<SyncAccount>, cx: &mut App| {
            this.update(cx, |this, cx| this.choose(account, cx)).ok();
        };
        AccountDialog::open(account, is_another, done, window, cx);
    }

    fn add_account(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(account) = self.account(cx) {
            Self::open_sign_in(account, true, window, cx);
        }
    }

    /// Which account the page shows, when there is more than one, and which one the vault has.
    fn choice_section(
        &self,
        account: &Entity<SyncAccount>,
        cx: &Context<Self>,
    ) -> Option<SettingsSection> {
        let sync = self.sync.upgrade()?;
        let sync = sync.read(cx);
        let this = cx.weak_entity();
        let choose = move |account: &Entity<SyncAccount>, _: &mut Window, cx: &mut App| {
            this.update(cx, |this, cx| this.choose(account, cx)).ok();
        };
        let accounts = SyncAccount::all_on(account.read(cx).server(), cx);
        let id = "sync.choose-account";
        let choice = account_choice(id, tr!("Account"), accounts, account, choose, cx);
        let choice = choice.map(|choice| {
            let row = SettingsRow::new("sync.account-choice", tr!("Account")).child(choice);
            match sync.account().filter(|_| sync.is_linked()) {
                Some(own) => row.description(match own.read(cx).email() {
                    Some(email) => tr!("This vault syncs with {email}"),
                    None => tr!("This vault syncs with an account that is signed out").to_string(),
                }),
                None => row,
            }
        });
        let mut known = self.followed.iter().map(|(account, _)| account);
        let first = known.find(|account| account.read(cx).is_first());
        let problem = first.and_then(|first| {
            let problem = first.read(cx).others_problem()?.clone();
            let first = first.clone();
            let again = move |_: &mut Window, cx: &mut App| first.update(cx, SyncAccount::reload);
            let row = SettingsRow::new("sync.other-accounts", tr!("Other accounts cannot be read"));
            let again = button(
                "sync.other-accounts-again",
                tr!("Try Again"),
                false,
                false,
                again,
            );
            Some(row.problem(Some(problem)).child(again))
        });
        let rows: Vec<_> = choice.into_iter().chain(problem).collect();
        (!rows.is_empty()).then(|| SettingsSection::untitled().children(rows))
    }

    /// An account whose session ended without the person.
    fn ended(email: &str, is_busy: bool, cx: &Context<Self>) -> SettingsSummary {
        let sign_in = Self::press(cx, Self::sign_in);
        let remove = Self::press(cx, |this, _, cx| this.sign_out(cx));
        SettingsSummary::new(
            tr!("{email} Is Signed Out"),
            tr!(
                "The vaults of this account stay on this computer and sync again after you sign in."
            ),
        )
        .icon(IconName::User)
        .child(button(
            "sync.remove-account",
            tr!("Remove"),
            false,
            is_busy,
            remove,
        ))
        .child(button("sync.open", tr!("Sign In…"), true, is_busy, sign_in))
    }

    fn signed_out(state: &AccountState, cx: &Context<Self>) -> SettingsSummary {
        let sign_in = Self::press(cx, Self::sign_in);
        let detail = match state {
            AccountState::Failed(problem) => problem.clone(),
            _ => tr!("Sign in only to have your notes on other devices or to share them.").into(),
        };
        SettingsSummary::new(tr!("You Can Write Without an Account"), detail)
            .icon(IconName::User)
            .child(button("sync.open", tr!("Sign In…"), true, false, sign_in))
    }

    fn person_section(
        &self,
        signed_in: &Account,
        server: &Server,
        cx: &Context<Self>,
    ) -> SettingsSection {
        let name = signed_in.display_name.as_deref().map(str::trim);
        let name = name.filter(|name| !name.is_empty());
        let title = name.unwrap_or(&signed_in.email).to_owned();
        let photo = self.about.as_ref().and_then(|about| about.photo.as_ref());
        let photo = photo.map(|photo| Arc::clone(&photo.image));
        let manage = Self::press(cx, |this, _, cx| this.manage(cx));
        let person = SettingsRow::new("sync.account", title.clone())
            .picture(face(photo, &title, px(32.), cx))
            .child(button(
                "sync.manage",
                tr!("Manage Account"),
                false,
                self.opening_page.is_some(),
                manage,
            ))
            .problem(self.page_problem.clone());
        let person = match name {
            Some(_) => person.description(signed_in.email.clone()),
            None => person,
        };
        let own_server = match server {
            Server::Official => None,
            Server::SelfHosted(address) => Some(
                SettingsRow::new("sync.account-server", tr!("Server"))
                    .icon(IconName::Server)
                    .child(Label::new(address.as_str().to_owned()).tone(Tone::Secondary)),
            ),
        };
        let retry = self.about_problem.as_ref().map(|problem| {
            let retry = Self::press(cx, |this, _, cx| this.read(cx));
            let retry = button("sync.profile-retry", tr!("Try Again"), false, false, retry);
            buttons("sync.profile-problem", Some(problem), [retry])
        });
        SettingsSection::untitled()
            .child(person)
            .children(self.unconfirmed_email(cx))
            .children(own_server)
            .children(retry)
            .footer(tr!(
                "Your name, photo, email, password, recovery key and devices are on a page in \
                 your browser."
            ))
    }

    fn unconfirmed_email(&self, cx: &Context<Self>) -> Option<SettingsRow> {
        let about = self.about.as_ref()?;
        if !about.is_email_unconfirmed() {
            return None;
        }
        let row = SettingsRow::new("sync.confirm-email", tr!("Confirm Your Email"))
            .icon(IconName::CircleWarning);
        let row = match &self.link_note {
            Some(Err(problem)) => row.problem(Some(problem.clone())),
            Some(Ok(note)) => row.description(note.clone()),
            None => row.description(tr!(
                "Open the link that was sent to {about}",
                about = about.profile.email
            )),
        };
        let send = Self::press(cx, |this, _, cx| this.send_link_again(cx));
        Some(row.child(button(
            "sync.confirm-again",
            tr!("Send Link Again"),
            false,
            self.sending_link.is_some(),
            send,
        )))
    }

    fn plan_section(&self, server: &Server, cx: &Context<Self>) -> Option<SettingsSection> {
        let usage = self.about.as_ref()?.usage?;
        let (title, detail, action) = match usage.plan {
            Plan::Free => (
                tr!("Free"),
                Some(tr!("Sync within these limits, for as long as you like")),
                Some(tr!("Meet the Dragon")),
            ),
            Plan::Dragon => (
                tr!("Dragon"),
                Some(tr!("More space, vaults and devices")),
                Some(tr!("Manage")),
            ),
            Plan::Unknown => (tr!("Your Plan"), None, None),
        };
        let page = cx.global::<SyncServices>().plans.clone();
        let page = page.filter(|_| *server == Server::Official);
        let is_free = usage.plan == Plan::Free;
        let action =
            action.and_then(|label| Self::page_button("sync.plans", label, is_free, page, cx));
        let row = SettingsRow::new("sync.plan", title).children(action);
        let row = match detail {
            None => row,
            Some(detail) => row.description(detail),
        };
        let count = |count: u64| count.to_string();
        let meters = div()
            .debug_selector(|| "sync.usage".to_owned())
            .flex()
            .flex_wrap()
            .gap_x(rems_from_px(24.))
            .gap_y(rems_from_px(12.))
            .px(rems_from_px(16.))
            .pt(rems_from_px(10.))
            .pb(rems_from_px(14.))
            .child(meter("sync.space", tr!("Space"), usage.bytes, space, cx))
            .child(meter(
                "sync.vaults",
                tr!("Your Vaults"),
                usage.vaults,
                count,
                cx,
            ))
            .child(meter(
                "sync.device-count",
                tr!("Devices"),
                usage.devices,
                count,
                cx,
            ));
        Some(
            SettingsSection::new(tr!("Plan"))
                .child(row)
                .child(meters)
                .footer(tr!("Vaults that other people share with you do not count.")),
        )
    }

    fn security_section(
        account: &SyncAccount,
        signed_in: &Account,
        cx: &Context<Self>,
    ) -> Option<SettingsSection> {
        let new_key = account.new_recovery_key().map(|_| {
            let show = Self::press(cx, Self::show_new_key);
            SettingsRow::new("sync.recovery", tr!("Recovery Key"))
                .icon(IconName::Key)
                .description(tr!("You did not save your new key yet"))
                .child(button(
                    "sync.show-key",
                    tr!("Show Key…"),
                    false,
                    false,
                    show,
                ))
        });
        let code = signed_in.key.as_ref().map(|code| {
            let theme = cx.theme();
            let code = div()
                .theme_font(&theme.fonts.mono)
                .text_size(theme.metrics.font_size - px(1.))
                .text_color(Tone::Secondary.color(theme))
                .child(code.to_string());
            SettingsRow::new("sync.code", tr!("Your Security Code"))
                .icon(IconName::UserCheck)
                .description(tr!("Read it to a person who wants to check that it is you"))
                .child(code)
        });
        let rows: Vec<_> = new_key.into_iter().chain(code).collect();
        (!rows.is_empty()).then(|| SettingsSection::new(tr!("Security")).children(rows))
    }

    /// `email` is there when the page has to say which account it means.
    fn sign_out_section(
        &self,
        email: Option<&str>,
        is_busy: bool,
        cx: &Context<Self>,
    ) -> SettingsSection {
        let add = Self::press(cx, Self::add_account);
        let add = SettingsRow::new("sync.add-account-row", tr!("Another Account"))
            .description(tr!(
                "Such as one for work. Each vault syncs with one account"
            ))
            .child(button(
                "sync.add-account",
                tr!("Add Account…"),
                false,
                is_busy,
                add,
            ));
        let (title, detail) = match email {
            Some(email) => (
                tr!("Sign Out of {email}"),
                tr!("The vaults of this account stay on this computer and stop syncing"),
            ),
            None => (
                tr!("Sign Out of This Account").to_string(),
                tr!("Your vaults stay on this computer and stop syncing"),
            ),
        };
        let sign_out = Self::press(cx, |this, _, cx| this.sign_out(cx));
        let row = SettingsRow::new("sync.sign-out-row", title)
            .description(detail)
            .problem(self.account_problem.clone())
            .child(button(
                "sync.sign-out",
                tr!("Sign Out"),
                false,
                is_busy,
                sign_out,
            ));
        SettingsSection::untitled().child(add).child(row)
    }

    fn sections(&self, cx: &Context<Self>) -> Option<Vec<AnyElement>> {
        let sync = self.sync.upgrade()?;
        let sync = sync.read(cx);
        let Some(account) = self.account(cx) else {
            return Some(vec![
                Self::signed_out(&AccountState::SignedOut, cx).into_any_element(),
            ]);
        };
        let choice = self.choice_section(&account, cx);
        let choice = choice.map(IntoElement::into_any_element);
        let has_many = SyncAccount::all_on(account.read(cx).server(), cx).len() > 1;
        let account = account.read(cx);
        let AccountState::SignedIn(signed_in) = account.state() else {
            let state = match (account.state(), account.email()) {
                (AccountState::Unknown, _) => None,
                (AccountState::SignedOut, Some(email)) => {
                    Some(Self::ended(email, account.is_busy(), cx))
                }
                (state, _) => Some(Self::signed_out(state, cx)),
            };
            let state = state.map(IntoElement::into_any_element);
            return Some(choice.into_iter().chain(state).collect());
        };
        let server = &sync.link()?.server;
        let sections = [
            choice,
            Some(
                self.person_section(signed_in, server, cx)
                    .into_any_element(),
            ),
            self.plan_section(server, cx)
                .map(IntoElement::into_any_element),
            Self::security_section(account, signed_in, cx).map(IntoElement::into_any_element),
            Some(
                self.sign_out_section(account.email().filter(|_| has_many), account.is_busy(), cx)
                    .into_any_element(),
            ),
        ];
        Some(sections.into_iter().flatten().collect())
    }
}

/// How much of a limit is used.
pub(crate) fn meter(
    id: &'static str,
    label: Text,
    quota: Quota,
    write: impl Fn(u64) -> String,
    cx: &App,
) -> Div {
    let used = write(quota.used);
    let share = quota
        .limit
        .map(|limit| (quota.used as f64 / limit as f64) as f32);
    let value = match quota.limit {
        Some(limit) => tr!("{used} of {limit}", limit = write(limit)),
        None => used,
    };
    let tone = match share {
        _ if quota.is_reached() => Tone::Error,
        Some(share) if share >= NEARLY_FULL => Tone::Warning,
        _ => Tone::Secondary,
    };
    let spoken = format!("{label}: {value}");
    div()
        .flex_1()
        .min_w(rems_from_px(150.))
        .flex()
        .flex_col()
        .gap(rems_from_px(6.))
        .child(
            div()
                .flex()
                .justify_between()
                .gap(rems_from_px(8.))
                .text_size(cx.theme().metrics.font_size - px(1.))
                .child(Label::new(label).size(LabelSize::Small))
                .child(Label::new(value).size(LabelSize::Small).tone(tone)),
        )
        .children(share.map(|share| ProgressBar::new(id, spoken, share)))
}

impl Render for AccountPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .gap(rems_from_px(20.))
            .children(self.sections(cx).into_iter().flatten())
    }
}
