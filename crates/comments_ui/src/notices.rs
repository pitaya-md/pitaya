//! Tells the user about mentions and answers that arrive while the app is open.

use std::{path::PathBuf, sync::Arc, time::Duration};

use async_channel::Sender;
use gpui::{App, BorrowAppContext, Context, Entity, Global, Task, WeakEntity, Window};
use jiff::Zoned;
use language::tr;
use markdown::ClockTime;
use native_ui::{Notification, Notifications};
use parking_lot::Mutex;
use rustc_hash::FxHashSet;
use serde::{Deserialize, Serialize};
use vault::{Vault, VaultPath};
use workspace::{OpenVault, Shell, Workspace};

use crate::{
    CommentsPanel,
    vault_comments::{Job, VaultComments},
};

/// How long the windows of the last time may take to come back after a click that started the app.
const STARTUP: Duration = Duration::from_secs(2);
/// A vault that syncs for the first time brings all of its old comments.
const LATEST: Duration = Duration::from_secs(24 * 60 * 60);
const MINUTE: Duration = Duration::from_secs(60);
/// More at once become a single message.
const AT_ONCE: usize = 3;
/// Sync brings the files one by one.
const GATHERING: Duration = Duration::from_secs(3);

/// What the user can still be told about the comments of one vault.
pub(crate) struct Notices {
    vault: WeakEntity<OpenVault>,
    /// The ids of the messages that were seen. Only the jobs of the vault use it.
    known: Arc<Mutex<FxHashSet<String>>>,
    /// What waits for more to come, or for the end of the quiet hours.
    held: Vec<Notice>,
    waiting: Option<Task<()>>,
}

#[derive(Clone, Debug)]
struct Notice {
    place: Place,
    author: String,
    is_mention: bool,
}

/// The tag of a message. A newer one about the same thread replaces it.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Place {
    vault: PathBuf,
    note: String,
    thread: String,
}

struct CommentNotifications {
    notifications: Notifications,
    /// What the user clicked, while its vault opens.
    clicked: Option<Place>,
}

impl Global for CommentNotifications {}

pub(crate) fn init(cx: &mut App) {
    let notifications = Notifications::new("comments", |tag, _, cx| respond(tag, cx), cx);
    cx.set_global(CommentNotifications {
        notifications,
        clicked: None,
    });
    cx.observe_new::<Workspace>(|workspace, window, cx| {
        let Some(window) = window else {
            return;
        };
        let root = workspace.vault().read(cx).vault().location().to_owned();
        let clicked = cx.update_global(|comments: &mut CommentNotifications, _| {
            comments.clicked.take_if(|place| place.vault == root)
        });
        if let Some(place) = clicked {
            cx.defer_in(window, move |workspace, window, cx| {
                show(&place, workspace, window, cx);
            });
        }
    })
    .detach();
}

/// Everything that `notes` say to `user` and that is not known yet.
fn news(
    vault: &Vault,
    paths: &[VaultPath],
    user: Option<&str>,
    known: &mut FxHashSet<String>,
) -> Vec<Notice> {
    let oldest = Zoned::now().timestamp() - LATEST;
    let mut news = Vec::new();
    let notes = paths.iter().filter_map(|path| {
        let notes = comments::commented_notes(vault, path);
        notes
            .inspect_err(|error| log::error!("cannot list the comments in {path}: {error}"))
            .ok()
    });
    for note in notes.flatten() {
        let comments = match comments::read(vault, &note) {
            Ok(comments) => comments,
            Err(error) => {
                log::warn!("cannot tell what is new in the comments of {note}: {error}");
                continue;
            }
        };
        news.extend(
            user.into_iter()
                .flat_map(|user| comments.news_for(user))
                .filter_map(|news| {
                    let message = news.message;
                    let is_new = !known.contains(&message.id)
                        && message.created_at >= oldest.as_millisecond();
                    is_new.then(|| Notice {
                        place: Place {
                            vault: vault.location().to_owned(),
                            note: note.to_string(),
                            thread: news.thread.to_owned(),
                        },
                        author: message.author_id.clone(),
                        is_mention: news.is_mention,
                    })
                }),
        );
        let messages = comments
            .threads
            .values()
            .flat_map(comments::Thread::messages);
        known.extend(messages.map(|message| message.id.clone()));
    }
    news
}

fn title_of(note: &str) -> &str {
    let name = note.rsplit('/').next().unwrap_or(note);
    name.strip_suffix(".md").unwrap_or(name)
}

impl Notices {
    /// Comments that are there when the vault opens are not news.
    pub fn new(open: &Entity<OpenVault>, jobs: &Sender<Job>) -> Self {
        let known = Arc::<Mutex<FxHashSet<String>>>::default();
        let seen = Arc::clone(&known);
        let look: Job = Box::new(move |vault| {
            news(vault, &[VaultPath::root()], None, &mut seen.lock());
        });
        if jobs.try_send(look).is_err() {
            log::error!("the comments of a closed vault cannot be read");
        }
        Self {
            vault: open.downgrade(),
            known,
            held: Vec::new(),
            waiting: None,
        }
    }
}

impl VaultComments {
    pub(crate) fn look_for_news(&mut self, paths: &[VaultPath], cx: &mut Context<Self>) {
        let account = self.sync().read(cx).account();
        let user = account.and_then(|account| account.read(cx).signed_in());
        let user = user.map(|account| account.user_id.to_string());
        let (paths, known) = (paths.to_vec(), Arc::clone(&self.notices().known));
        let news = self.run(move |vault| news(vault, &paths, user.as_deref(), &mut known.lock()));
        cx.spawn(async move |this, cx| {
            if let Ok(news) = news.await
                && !news.is_empty()
            {
                this.update(cx, |this, cx| {
                    this.notices().held.extend(news);
                    if this.notices().waiting.is_none() {
                        this.tell_after(GATHERING, cx);
                    }
                })
                .ok();
            }
        })
        .detach();
    }

    fn tell_after(&mut self, wait: Duration, cx: &mut Context<Self>) {
        self.notices().waiting = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            this.update(cx, |this, cx| this.tell(cx)).ok();
        }));
    }

    /// Shows what is held, or waits while the quiet hours last.
    fn tell(&mut self, cx: &mut Context<Self>) {
        let Some(vault) = self.notices().vault.upgrade() else {
            return;
        };
        let settings = vault.read(cx).settings(cx).tasks.clone();
        self.notices().waiting = None;
        if !settings.mentions {
            self.notices().held.clear();
            return;
        }
        let now = Zoned::now();
        let part = |value: i8| u8::try_from(value).unwrap_or_default();
        let time = ClockTime::new(part(now.hour()), part(now.minute()));
        if time.is_some_and(|time| settings.is_quiet_at(time)) {
            return self.tell_after(MINUTE, cx);
        }
        let held = std::mem::take(&mut self.notices().held);
        let messages = self.messages(held, settings.sound, cx);
        let notifications = cx.global::<CommentNotifications>().notifications;
        for message in messages {
            notifications.show(message, cx);
        }
    }

    /// Leaves out what was written, because a locked screen can show the messages.
    fn messages(&self, notices: Vec<Notice>, has_sound: bool, cx: &App) -> Vec<Notification> {
        let message = |place: &Place, title: String, body: String| Notification {
            tag: serde_json::json!(place).to_string(),
            title,
            body,
            actions: Vec::new(),
            has_sound,
        };
        if notices.len() > AT_ONCE
            && let Some(last) = notices.last()
        {
            let title = tr!("{count} new comments for you", count = notices.len());
            let body = tr!("The latest is in {note}", note = title_of(&last.place.note));
            return vec![message(&last.place, title, body)];
        }
        let members = self.sync().read(cx).members();
        let messages = notices.iter().map(|notice| {
            let mut members = members.iter();
            let author = members.find(|member| member.user_id.as_str() == notice.author);
            let author = author.map_or(tr!("Someone").as_str(), sync_ui::member_name);
            let title = match notice.is_mention {
                true => tr!("{author} mentioned you"),
                false => tr!("{author} replied"),
            };
            let body = tr!("In {note}", note = title_of(&notice.place.note));
            message(&notice.place, title, body)
        });
        messages.collect()
    }
}

/// The user clicked a message. Its vault opens first when it has no window.
fn respond(tag: &str, cx: &mut App) {
    let Ok(place) = serde_json::from_str::<Place>(tag) else {
        return;
    };
    let root = place.vault.clone();
    let shells = cx.windows().into_iter();
    let shells: Vec<_> = shells
        .filter_map(|window| window.downcast::<Shell>())
        .collect();
    let mut is_running = false;
    for shell in shells {
        let is_shown = shell.update(cx, |shell, window, cx| {
            let workspace = shell.workspace()?.clone();
            is_running = true;
            let is_here = workspace.read(cx).vault().read(cx).vault().location() == root;
            is_here.then(|| {
                window.activate_window();
                workspace.update(cx, |workspace, cx| show(&place, workspace, window, cx));
            })
        });
        if matches!(is_shown, Ok(Some(()))) {
            return cx.activate(true);
        }
    }
    cx.global_mut::<CommentNotifications>().clicked = Some(place);
    let wait = if is_running { Duration::ZERO } else { STARTUP };
    let timer = cx.background_executor().timer(wait);
    cx.spawn(async move |cx| {
        timer.await;
        cx.update(|cx| {
            workspace::open_vault(root, None, cx);
            cx.activate(true);
        });
    })
    .detach();
}

fn show(
    place: &Place,
    workspace: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    let Ok(note) = VaultPath::parse(&place.note) else {
        return;
    };
    let vault = workspace.vault().clone();
    if !vault.read(cx).files().contains(&note) {
        return;
    }
    let comments = VaultComments::of(&vault, cx);
    comments.update(cx, |comments, cx| {
        comments.show_thread(note.clone(), place.thread.clone(), cx);
    });
    workspace.open_path(note, None, window, cx);
    workspace.show_panel(CommentsPanel::ID, window, cx);
}
