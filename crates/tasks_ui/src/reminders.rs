use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use gpui::{App, AppContext, BorrowAppContext, Entity, Global, Subscription, Task, WeakEntity};
use jiff::{Timestamp, Zoned};
use language::tr;
use live_index::{Answered, IndexQuery, LiveIndex};
use native_ui::{Notification, Notifications};
use notes_index::Snapshot;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use settings::{TasksSettings, VaultFile, VaultSettings};
use tasks::{
    About, ChangeError, DatedTasks, Message, Plan, REMINDER_ACTIONS, TaskItem, TaskMark,
    change_closed_task, reminder_answer,
};
use vault::{Vault, VaultPath};
use workspace::{AppStore, OpenVault, Shell, Workspace};

use crate::{
    edit,
    tasks_page::{TasksTab, open_task, open_tasks},
};

/// How long the windows of the last time may take to come back after a click that started the app.
const STARTUP: Duration = Duration::from_secs(2);

/// Tells the user about tasks, also in vaults that have no window.
pub struct Reminders {
    notifications: Notifications,
    vaults: Vec<Watched>,
    /// Answers for a vault that is still opening.
    waiting: Vec<Response>,
    /// Whether the windows of the last time may still come back.
    is_starting: bool,
    _clock: Task<()>,
}

impl Global for Reminders {}

/// Nothing until the index has read every note, or when the vault was not open since the app
/// started.
type KnownTasks = Option<Arc<DatedTasks>>;

/// What the reminders know about a vault.
struct Watched {
    root: PathBuf,
    vault: Option<WeakEntity<OpenVault>>,
    tasks: KnownTasks,
    settings: TasksSettings,
    plan: Plan,
    /// The plan in the state of the app.
    kept: Option<Plan>,
    /// Everything until this time was shown.
    shown_until: Timestamp,
    /// Whether messages that came while the app did not run can still show.
    is_new: bool,
    /// Whether the app is asking if the folder of a closed vault is still there.
    is_looking: bool,
    /// The tags of messages about tasks that can still be on the screen.
    shown: Vec<String>,
    _tasks: Option<(Entity<IndexQuery<KnownTasks>>, [Subscription; 2])>,
}

#[derive(Clone)]
struct Response {
    root: PathBuf,
    about: About,
    action: Option<String>,
}

/// Names a message, also after the app started again.
#[derive(Serialize, Deserialize)]
struct Tag {
    vault: PathBuf,
    about: About,
}

pub(crate) fn init(cx: &mut App) {
    let notifications = Notifications::new("tasks", respond, cx);
    let clock = cx.spawn(async move |cx| {
        loop {
            let second = u64::try_from(Zoned::now().second()).unwrap_or_default();
            let rest = Duration::from_secs(60_u64.saturating_sub(second).max(1));
            cx.background_executor().timer(rest).await;
            cx.update(|cx| Reminders::check(&Zoned::now(), cx));
        }
    });
    cx.set_global(Reminders {
        notifications,
        vaults: Vec::new(),
        waiting: Vec::new(),
        is_starting: true,
        _clock: clock,
    });
    cx.spawn(async move |cx| {
        cx.background_executor().timer(STARTUP).await;
        cx.update(|cx| cx.global_mut::<Reminders>().is_starting = false);
    })
    .detach();
    cx.observe_new::<OpenVault>(|_, _, cx| {
        let vault = cx.entity();
        cx.defer(move |cx| watch(&vault, cx));
    })
    .detach();
}

fn root_of(vault: &Entity<OpenVault>, cx: &App) -> PathBuf {
    vault.read(cx).vault().location().to_owned()
}

fn watch(vault: &Entity<OpenVault>, cx: &mut App) {
    let root = root_of(vault, cx);
    let index = LiveIndex::of(vault, cx);
    let question = |notes: &Snapshot| {
        let is_complete = notes.waiting() == 0;
        is_complete.then(|| Arc::new(DatedTasks::read(notes)))
    };
    let query = cx.new(|cx| IndexQuery::new(&index, question, cx));
    let answered = root.clone();
    let subscriptions = [
        cx.observe(&query, |query, cx| query.update(cx, IndexQuery::refresh)),
        cx.subscribe(&query, move |query, _: &Answered, cx| {
            if let Some(Some(tasks)) = query.read(cx).latest().cloned() {
                follow(&answered, tasks, cx);
            }
        }),
    ];
    query.update(cx, IndexQuery::refresh);
    let released = root.clone();
    cx.observe_release(vault, move |_, cx| {
        cx.update_global(|reminders: &mut Reminders, _| {
            if let Some(watched) = reminders.of(&released) {
                watched._tasks = None;
            }
        });
    })
    .detach();

    let mut known = AppStore::state(cx).vaults.iter();
    let known = known.find(|known| known.path == root);
    let kept = known.and_then(|known| known.reminders.clone());
    let vault = vault.downgrade();
    cx.update_global(|reminders: &mut Reminders, _| {
        if reminders.of(&root).is_none() {
            let watched = Watched::new(root.clone(), kept, Timestamp::now());
            reminders.vaults.push(watched);
        }
        if let Some(watched) = reminders.of(&root) {
            watched.vault = Some(vault);
            watched._tasks = Some((query, subscriptions));
        }
    });
}

/// Takes the messages away whose tasks are done or remind at another time now.
fn follow(root: &Path, tasks: Arc<DatedTasks>, cx: &mut App) {
    cx.update_global(|reminders: &mut Reminders, cx| {
        let notifications = reminders.notifications;
        let Some(watched) = reminders.of(root) else {
            return;
        };
        if !watched.shown.is_empty() {
            let tags = tasks.named.iter().map(TaskMark::of);
            let tags: HashSet<_> = tags.map(|mark| tag(root, About::Task(mark))).collect();
            for tag in watched.shown.extract_if(.., |tag| !tags.contains(tag)) {
                notifications.dismiss(&tag, cx);
            }
        }
        watched.tasks = Some(tasks);
    });
    Reminders::check(&Zoned::now(), cx);
    let waiting = cx.update_global(|reminders: &mut Reminders, _| {
        let waiting = &mut reminders.waiting;
        let waiting = waiting.extract_if(.., |response| response.root == root);
        waiting.collect::<Vec<_>>()
    });
    for response in waiting {
        answer(response, cx);
    }
}

fn tag(root: &Path, about: About) -> String {
    let tag = Tag {
        vault: root.to_owned(),
        about,
    };
    serde_json::to_string(&tag)
        .inspect_err(|error| log::error!("a reminder has no name: {error}"))
        .unwrap_or_default()
}

impl Watched {
    fn new(root: PathBuf, kept: Option<Value>, now: Timestamp) -> Self {
        let kept = kept.and_then(|kept| {
            serde_json::from_value::<Plan>(kept)
                .inspect_err(|error| {
                    // The whole error can quote a task.
                    log::error!("the kept reminders cannot be read: {:?}", error.classify());
                })
                .ok()
        });
        Self {
            root,
            vault: None,
            tasks: None,
            settings: TasksSettings::default(),
            plan: kept.clone().unwrap_or_default(),
            kept,
            shown_until: now,
            is_new: true,
            is_looking: false,
            shown: Vec::new(),
            _tasks: None,
        }
    }

    fn open(&self) -> Option<Entity<OpenVault>> {
        self.vault.as_ref()?.upgrade()
    }

    /// The messages that became due since the last time.
    fn take_due(&mut self, now: &Zoned) -> Vec<Message> {
        let was_missed = |message: &Message| {
            let kept = self.kept.as_ref().filter(|_| self.is_new);
            kept.is_some_and(|kept| !kept.lacks(message))
        };
        let messages = self.plan.messages.iter().filter(|message| {
            let is_later = message.time(now).is_some_and(|at| at > self.shown_until);
            message.is_due(now) && (is_later || was_missed(message))
        });
        let due = messages.cloned().collect();
        self.shown_until = now.timestamp();
        self.is_new = false;
        due
    }

    /// Shows what became due, and returns the plan when the app has to keep another one.
    fn show_due(
        &mut self,
        now: &Zoned,
        notifications: Notifications,
        cx: &mut App,
    ) -> Option<(PathBuf, Plan)> {
        for message in self.take_due(now) {
            let tag = tag(&self.root, message.about.clone());
            let is_task = matches!(message.about, About::Task(_));
            if is_task {
                self.shown.push(tag.clone());
            }
            let message = Notification {
                tag,
                title: message.title,
                body: message.body,
                actions: if is_task {
                    REMINDER_ACTIONS
                        .map(|(id, label)| (id, label.as_str()))
                        .to_vec()
                } else {
                    Vec::new()
                },
                has_sound: self.plan.has_sound,
            };
            notifications.show(message, cx);
        }
        let next = self.plan.after(now);
        if self.kept.as_ref() == Some(&next) {
            return None;
        }
        self.kept = Some(next.clone());
        Some((self.root.clone(), next))
    }
}

impl Reminders {
    fn of(&mut self, root: &Path) -> Option<&mut Watched> {
        self.vaults.iter_mut().find(|watched| watched.root == root)
    }

    /// Follows the list of vaults: one that left it says nothing any more.
    fn follow_list(&mut self, mut known: HashMap<PathBuf, Option<Value>>, now: &Zoned) {
        self.vaults.retain(|watched| {
            let is_known = known.remove(&watched.root).is_some();
            is_known || watched.open().is_some()
        });
        let new = known.into_iter().filter(|(_, kept)| kept.is_some());
        let new = new.map(|(root, kept)| Watched::new(root, kept, now.timestamp()));
        self.vaults.extend(new);
    }

    /// Shows what became due since the last time.
    pub fn check(now: &Zoned, cx: &mut App) {
        let known = AppStore::state(cx).vaults.iter();
        let known = known.map(|vault| (vault.path.clone(), vault.reminders.clone()));
        let known = known.collect();
        let (changed, closed) = cx.update_global(|reminders: &mut Self, cx| {
            let notifications = reminders.notifications;
            reminders.follow_list(known, now);
            let (mut changed, mut closed) = (Vec::new(), Vec::new());
            for watched in &mut reminders.vaults {
                let open = watched.open();
                if let Some(vault) = &open {
                    watched.settings = vault.read(cx).settings(cx).tasks.clone();
                }
                match &watched.tasks {
                    Some(tasks) => watched.plan = Plan::new(tasks, &watched.settings, now),
                    None if open.is_some() => continue,
                    None => {}
                }
                let is_due = |message: &Message| message.is_due(now);
                let has_due = watched.plan.messages.iter().any(is_due);
                if has_due && open.is_none() {
                    if !std::mem::replace(&mut watched.is_looking, true) {
                        closed.push(watched.root.clone());
                    }
                    continue;
                }
                changed.extend(watched.show_due(now, notifications, cx));
            }
            (changed, closed)
        });
        keep(changed, cx);
        for root in closed {
            Self::check_closed(root, now.clone(), cx);
        }
    }

    /// Shows what is due in a vault without a window when its folder is still there. A folder in the
    /// network can take long to answer.
    fn check_closed(root: PathBuf, now: Zoned, cx: &mut App) {
        let folder = root.clone();
        let is_there = cx.background_spawn(async move { folder.is_dir() });
        cx.spawn(async move |cx| {
            let is_there = is_there.await;
            cx.update(|cx| {
                let changed = cx.update_global(|reminders: &mut Self, cx| {
                    let notifications = reminders.notifications;
                    let watched = reminders.of(&root)?;
                    watched.is_looking = false;
                    if !is_there || watched.open().is_some() {
                        return None;
                    }
                    watched.show_due(&now, notifications, cx)
                });
                keep(changed, cx);
            });
        })
        .detach();
    }
}

fn keep(changed: impl IntoIterator<Item = (PathBuf, Plan)>, cx: &mut App) {
    for (root, plan) in changed {
        match serde_json::to_value(plan) {
            Ok(plan) => AppStore::set_reminders(&root, plan, cx),
            Err(error) => log::error!("the reminders cannot be kept: {error}"),
        }
    }
}

/// The user answered a message.
fn respond(tag: &str, action: Option<&str>, cx: &mut App) {
    let Ok(Tag { vault, about }) = serde_json::from_str(tag) else {
        return;
    };
    let response = Response {
        root: vault,
        about,
        action: action.map(str::to_owned),
    };
    let reminders = cx.global_mut::<Reminders>();
    let is_starting = reminders.is_starting;
    let watched = reminders.of(&response.root);
    let is_open = watched.as_ref().is_some_and(|it| it.open().is_some());
    if is_open && watched.is_some_and(|watched| watched.tasks.is_some()) {
        return answer(response, cx);
    }
    if is_open || !is_starting {
        return answer_closed(response, cx);
    }
    cx.spawn(async move |cx| {
        cx.background_executor().timer(STARTUP).await;
        cx.update(|cx| {
            let watched = cx.global_mut::<Reminders>().of(&response.root);
            let is_ready = watched.is_some_and(|it| it.open().is_some() && it.tasks.is_some());
            match is_ready {
                true => answer(response, cx),
                false => answer_closed(response, cx),
            }
        });
    })
    .detach();
}

/// Answers for a vault without a window. A button changes the note and opens nothing, unless this
/// person may not change everything there, or the app does not know it: only an open vault can tell.
fn answer_closed(response: Response, cx: &mut App) {
    let mut vaults = AppStore::state(cx).vaults.iter();
    let known = vaults.find(|vault| vault.path == response.root);
    let has_full_access = known.is_some_and(|vault| vault.has_full_access);
    let watched = cx.global_mut::<Reminders>().of(&response.root);
    let is_opening = watched.is_some_and(|watched| watched.open().is_some());
    let action = response
        .action
        .clone()
        .filter(|_| has_full_access && !is_opening);
    let (Some(action), About::Task(mark)) = (action, response.about.clone()) else {
        let root = response.root.clone();
        cx.global_mut::<Reminders>().waiting.push(response);
        return workspace::open_vault(root, None, cx);
    };
    let root = response.root.clone();
    let changed = cx.background_spawn(async move {
        let (vault, _events) = Vault::open_guest(&root).map_err(ChangeError::from)?;
        let settings = VaultSettings::load(&vault)?.tasks;
        let Some(change) = reminder_answer(&action, &Zoned::now(), &settings) else {
            return Ok(None);
        };
        let is_it = |task: &TaskItem| TaskMark::of(task) == mark;
        let tasks = change_closed_task(&vault, &mark.note, is_it, &change)?;
        anyhow::Ok(tasks.map(|tasks| (mark.note, tasks, settings)))
    });
    cx.spawn(async move |cx| {
        let changed = changed.await;
        cx.update(|cx| match changed {
            Ok(Some((note, tasks, settings))) => {
                take_note(&response, &note, &tasks, &settings, cx);
            }
            Ok(None) => {}
            Err(error) => {
                // The error names the note, so only the user reads it.
                log::error!("a reminder was not answered");
                let message = Notification {
                    tag: tag(&response.root, response.about),
                    title: tr!("The task was not changed").to_string(),
                    body: format!("{error:#}"),
                    actions: Vec::new(),
                    has_sound: false,
                };
                cx.global::<Reminders>().notifications.show(message, cx);
            }
        });
    })
    .detach();
}

/// Plans the reminders of a note that changed while its vault has no window.
fn take_note(
    response: &Response,
    note: &VaultPath,
    tasks: &[TaskItem],
    settings: &TasksSettings,
    cx: &mut App,
) {
    let tag = tag(&response.root, response.about.clone());
    cx.update_global(|reminders: &mut Reminders, cx| {
        reminders.notifications.dismiss(&tag, cx);
        let Some(watched) = reminders.of(&response.root) else {
            return;
        };
        watched.shown.retain(|shown| *shown != tag);
        match &mut watched.tasks {
            Some(known) => Arc::make_mut(known).change_note(note, tasks),
            None => watched.plan.change_note(note, tasks, settings),
        }
    });
    Reminders::check(&Zoned::now(), cx);
}

/// Does what the user asked for in a vault that is open.
fn answer(response: Response, cx: &mut App) {
    let Response {
        root,
        about,
        action,
    } = response;
    let found = cx.update_global(|reminders: &mut Reminders, _| {
        let watched = reminders.of(&root)?;
        let mut tasks = watched.tasks.iter().flat_map(|tasks| tasks.named.iter());
        let is_it = |task: &&TaskItem| About::Task(TaskMark::of(task)) == about;
        let task = tasks.find(is_it).cloned();
        Some((watched.open()?, watched.settings.clone(), task))
    });
    let Some((vault, settings, task)) = found else {
        return;
    };
    let Some(action) = action else {
        workspace::open_vault(root, None, cx);
        cx.activate(true);
        return show(&about, task, &vault, cx);
    };
    let Some(task) = task else {
        log::info!("a task changed before its reminder was answered");
        return;
    };
    let workspace = in_window(&vault, cx, |workspace, _, cx| {
        workspace.update(cx, |_, cx| cx.weak_entity())
    });
    if let (Some(change), Some(workspace)) = (
        reminder_answer(&action, &Zoned::now(), &settings),
        workspace,
    ) {
        edit::run(task, change, &vault, workspace, cx);
    }
}

/// Shows the task in its note, or the page of today for a digest.
fn show(about: &About, task: Option<TaskItem>, vault: &Entity<OpenVault>, cx: &mut App) {
    let note = match about {
        About::Task(mark) => Some(mark.note.clone()),
        About::Digest(_) => None,
    };
    in_window(vault, cx, |workspace, window, cx| {
        workspace.update(cx, |workspace, cx| match (task, note) {
            (Some(task), _) => open_task(&task, workspace, window, cx),
            (None, Some(note)) if workspace.vault().read(cx).files().contains(&note) => {
                workspace.open_path(note, None, window, cx);
            }
            _ => {
                open_tasks(Some(TasksTab::Today), workspace, window, cx);
            }
        });
    });
}

fn in_window<R>(
    vault: &Entity<OpenVault>,
    cx: &mut App,
    act: impl FnOnce(&Entity<Workspace>, &mut gpui::Window, &mut App) -> R,
) -> Option<R> {
    let shells = cx.windows().into_iter();
    let shells: Vec<_> = shells
        .filter_map(|window| window.downcast::<Shell>())
        .collect();
    let (shell, workspace) = shells.into_iter().find_map(|shell| {
        let workspace = shell.read(cx).ok()?.workspace()?.clone();
        (workspace.read(cx).vault() == vault).then_some((shell, workspace))
    })?;
    let acted = shell.update(cx, |_, window, cx| act(&workspace, window, cx));
    acted
        .inspect_err(|error| log::error!("a reminder was not answered: {error:#}"))
        .ok()
}
