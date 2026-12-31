use std::{
    sync::mpsc::{self, RecvTimeoutError},
    thread,
    time::Duration,
};

use async_channel::{Receiver, Sender};
use gpui::{
    App, AppContext, AsyncApp, Context, Entity, EventEmitter, Subscription, Task, WeakEntity,
};
use sync::UserId;
use sync_client::{AccountEvent, AccountEvents, Client, Error, Result};

use crate::SyncAccount;

const LISTEN_AGAIN: Duration = Duration::from_secs(2);
const LISTEN_AGAIN_AT_MOST: Duration = Duration::from_secs(5 * 60);
/// One action of a person can change many things at once. What comes in this time counts as one.
const TOGETHER: Duration = Duration::from_millis(200);

/// What the server tells about an account while someone holds this: its teams, their people and
/// vaults, and invitations. [`AccountEvent::Reset`] also comes after every new connection.
pub struct AccountNews {
    account: Entity<SyncAccount>,
    /// Whose news these are.
    user: Option<UserId>,
    listening: Option<Listening>,
    _changes: Subscription,
}

struct Listening {
    /// Ends the thread that listens to the server when it is dropped.
    _stop: mpsc::Sender<()>,
    _pass_on: Task<()>,
}

impl EventEmitter<AccountEvent> for AccountNews {}

impl SyncAccount {
    /// Everyone who wants the news of an account shares one connection. It ends with the last of
    /// them.
    pub fn news(this: &Entity<Self>, cx: &mut App) -> Entity<AccountNews> {
        if let Some(news) = this.read(cx).news.upgrade() {
            return news;
        }
        let news = cx.new(|cx| {
            let mut news = AccountNews {
                account: this.clone(),
                user: None,
                listening: None,
                _changes: cx.observe(this, |news: &mut AccountNews, _, cx| news.follow(cx)),
            };
            news.follow(cx);
            news
        });
        let shared = news.downgrade();
        this.update(cx, |account, _| account.news = shared);
        news
    }
}

impl AccountNews {
    fn follow(&mut self, cx: &mut Context<Self>) {
        let account = self.account.read(cx);
        let user = account.signed_in().map(|account| account.user_id.clone());
        if self.user == user {
            return;
        }
        self.listening = None;
        self.user = user;
        if self.user.is_some() {
            let client = account.client().clone();
            self.listening = Listening::start(client, cx);
        }
    }
}

impl Listening {
    fn start(client: Client, cx: &Context<AccountNews>) -> Option<Self> {
        let (tell, told) = async_channel::unbounded();
        let (stop, stopped) = mpsc::channel();
        let thread = thread::Builder::new().name("account events".to_owned());
        if let Err(error) = thread.spawn(move || listen(&client, &tell, &stopped)) {
            log::error!("cannot listen for changes of the account: {error}");
            return None;
        }
        Some(Self {
            _stop: stop,
            _pass_on: cx.spawn(async move |this, cx| pass_on(told, this, cx).await),
        })
    }
}

async fn pass_on(told: Receiver<AccountEvent>, news: WeakEntity<AccountNews>, cx: &mut AsyncApp) {
    while let Ok(first) = told.recv().await {
        cx.background_executor().timer(TOGETHER).await;
        let mut events = vec![first];
        while let Ok(event) = told.try_recv() {
            if !events.contains(&event) {
                events.push(event);
            }
        }
        if events.contains(&AccountEvent::Reset) {
            events = vec![AccountEvent::Reset];
        }
        let passed_on = news.update(cx, |_, cx| {
            for event in events {
                cx.emit(event);
            }
        });
        if passed_on.is_err() {
            return;
        }
    }
}

/// Waits for the server to say that something changed. After the end this can take until the server
/// sends something or the connection times out.
fn listen(client: &Client, tell: &Sender<AccountEvent>, stopped: &mpsc::Receiver<()>) {
    let mut pause = LISTEN_AGAIN;
    loop {
        let mut wait = pause;
        match connect(client) {
            Ok(None) => return,
            Ok(Some(events)) => {
                if tell.try_send(AccountEvent::Reset).is_err() {
                    return;
                }
                for event in events {
                    match event {
                        Ok(AccountEvent::Ping) if tell.is_closed() => return,
                        Ok(AccountEvent::Ping) => {}
                        Ok(event) => {
                            if tell.try_send(event).is_err() {
                                return;
                            }
                        }
                        Err(error) => {
                            log::debug!("the connection for the account ended: {error}");
                            break;
                        }
                    }
                    pause = LISTEN_AGAIN;
                    wait = pause;
                }
            }
            Err(Error::Busy { retry_after }) => wait = wait.max(retry_after),
            Err(error) if error.is_temporary() => {
                log::debug!("no connection for the account: {error}");
            }
            Err(error) => {
                log::warn!("the server tells nothing about the account: {error}");
                return;
            }
        }
        if !matches!(stopped.recv_timeout(wait), Err(RecvTimeoutError::Timeout)) {
            return;
        }
        pause = (pause * 2).min(LISTEN_AGAIN_AT_MOST);
    }
}

/// Nothing when the server is too old to tell.
fn connect(client: &Client) -> Result<Option<AccountEvents>> {
    match client.capabilities()?.account_events {
        true => client.account_events().map(Some),
        false => Ok(None),
    }
}
