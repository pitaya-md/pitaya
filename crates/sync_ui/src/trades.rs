//! Tells a person what became of restricted folders and notes that traded names with open ones.

use gpui::{App, AsyncApp, Context, Entity, EventEmitter, SharedString, WeakEntity, Window};
use language::tr;
use rustc_hash::FxHashSet;
use sync::{PathRule, wire::VaultOverview};
use sync_client::VaultFiles;
use sync_engine::{Closed, Held};
use ui::{Toast, ToastKind};
use vault::VaultPath;
use workspace::{OpenVault, Workspace};

use crate::{VaultSync, form::confirm};

/// A folder that a person can open again, as it was when the notice about it came.
#[derive(Clone)]
struct Reopening {
    before: PathRule,
    rule: Option<PathRule>,
    files: FxHashSet<VaultPath>,
}

impl Reopening {
    fn new(before: PathRule, overview: Option<&VaultOverview>, vault: &OpenVault) -> Self {
        let rules = overview.map(|overview| overview.rules.items.iter());
        let rule = rules.and_then(|mut rules| rules.find(|rule| rule.path == before.path));
        Self {
            rule: rule.cloned(),
            files: files_in(&before.path, vault).cloned().collect(),
            before,
        }
    }

    fn arrivals(&self, vault: &OpenVault) -> usize {
        let files = files_in(&self.before.path, vault);
        files.filter(|path| !self.files.contains(*path)).count()
    }
}

fn files_in<'a>(folder: &'a str, vault: &'a OpenVault) -> impl Iterator<Item = &'a VaultPath> {
    let entries = vault.files().entries().filter(|entry| !entry.is_folder());
    let paths = entries.map(|entry| entry.path());
    paths.filter(move |path| path.as_str().starts_with(folder))
}

fn is_same(rule: &PathRule, other: &PathRule) -> bool {
    let has_all = |rule: &PathRule, other: &PathRule| {
        let mut entries = other.entries.iter();
        entries.all(|entry| rule.entries.contains(entry))
    };
    rule.restricted == other.restricted && has_all(rule, other) && has_all(other, rule)
}

#[derive(Clone)]
pub(crate) enum Trade {
    Closed(Closed),
    Held(Vec<Held>),
}

impl EventEmitter<Trade> for VaultSync {}

/// What the person was told about since sync started.
#[derive(Default)]
pub(crate) struct Told {
    closed: usize,
    held: Vec<Held>,
}

impl Told {
    /// The news among everything that the engine knows.
    pub fn take(&mut self, closed: &[Closed], held: &[Held]) -> Vec<Trade> {
        let news = closed.iter().skip(self.closed).cloned();
        let mut news: Vec<_> = news.map(Trade::Closed).collect();
        self.closed = closed.len();
        if held.iter().any(|held| !self.held.contains(held)) {
            news.push(Trade::Held(held.to_vec()));
        }
        self.held = held.to_vec();
        news
    }
}

pub(crate) fn follow(sync: &Entity<VaultSync>, cx: &mut Context<Workspace>) {
    cx.subscribe(sync, |workspace, sync, trade, cx| match trade {
        Trade::Closed(closed) => show_closed(closed, workspace, &sync, cx),
        Trade::Held(held) => show_held(held, workspace, cx),
    })
    .detach();
}

fn name(path: &str) -> &str {
    let path = path.trim_end_matches('/');
    path.strip_suffix(".md").unwrap_or(path)
}

/// It stays until the person dismisses it, like the other one, because other people miss notes
/// meanwhile.
fn show_closed(
    closed: &Closed,
    workspace: &Workspace,
    sync: &Entity<VaultSync>,
    cx: &mut Context<Workspace>,
) {
    let title = tr!("“{name}” is restricted now", name = name(&closed.path));
    let toast = Toast::new(ToastKind::Error, title);
    let toast = match closed.reopen.clone() {
        Some(rule) => {
            let folder = name(&rule.path).to_owned();
            let overview = sync.read(cx).overview();
            let reopening = Reopening::new(rule.clone(), overview, workspace.vault().read(cx));
            let (sync, workspace) = (sync.downgrade(), cx.weak_entity());
            let reason = if rule.path == closed.path {
                tr!("It has the name that a restricted folder had before.").to_string()
            } else {
                tr!("It traded names with “{folder}”, so both are restricted.")
            };
            toast
                .description(tr!(
                    "{reason} The notes in “{folder}” go to Deleted Notes on the computers of \
                     everyone without access. They come back when you open the folder."
                ))
                .action(tr!("Open “{folder}”…"), move |window, cx| {
                    let (sync, workspace) = (sync.clone(), workspace.clone());
                    reopen(reopening.clone(), sync, workspace, window, cx);
                })
        }
        None => toast.description(tr!(
            "It traded places with something restricted, and its text stays with the people who \
             had access. You can change that under Access."
        )),
    };
    workspace.show_toast(toast, cx);
}

fn reopen(
    reopening: Reopening,
    sync: WeakEntity<VaultSync>,
    workspace: WeakEntity<Workspace>,
    window: &mut Window,
    cx: &mut App,
) {
    let folder = name(&reopening.before.path).to_owned();
    let arrivals = workspace.read_with(cx, |workspace, cx| {
        reopening.arrivals(workspace.vault().read(cx))
    });
    let Ok(arrivals) = arrivals else {
        return;
    };
    let mut message = tr!(
        "Everyone who could read these notes before gets them back. They can also read the \
         earlier versions of notes that were deleted in “{folder}” while it was restricted."
    );
    if arrivals > 0 {
        let opens = tr!(
            arrivals,
            one: "This also opens {arrivals} file that was not there when the notice came.",
            other: "This also opens {arrivals} files that were not there when the notice came.",
        );
        message = format!("{opens} {message}");
    }
    let answer = confirm(
        tr!("Open “{folder}” again?"),
        message,
        tr!("Open Folder"),
        window,
        cx,
    );
    cx.spawn(async move |cx| {
        if !answer.await {
            return;
        }
        let change = move |files: &VaultFiles| {
            let Reopening { before, rule, .. } = reopening;
            let path = before.path.clone();
            let mut is_open = true;
            let client = files.client();
            client.change_path_rule(files.vault(), &path, |now| {
                if rule.is_some_and(|rule| is_same(&rule, now)) {
                    *now = before;
                } else {
                    is_open = is_same(&before, now);
                }
            })?;
            Ok(is_open)
        };
        let Ok(changed) = sync.update(cx, |sync, cx| sync.change_access(change, cx)) else {
            return;
        };
        match changed.await {
            Ok(true) => {}
            Ok(false) => {
                let title = tr!("“{folder}” was not opened");
                let reason = tr!(
                    "Its access changed after the notice. Choose who can open it under Access."
                );
                show_problem(title, reason.into(), &workspace, cx);
            }
            Err(problem) => {
                let title = tr!("“{folder}” is still restricted");
                show_problem(title, problem, &workspace, cx);
            }
        }
    })
    .detach();
}

fn show_problem(
    title: String,
    problem: SharedString,
    workspace: &WeakEntity<Workspace>,
    cx: &mut AsyncApp,
) {
    workspace
        .update(cx, |workspace, cx| {
            let toast = Toast::new(ToastKind::Error, title).description(problem);
            workspace.show_toast(toast, cx);
        })
        .ok();
}

fn show_held(held: &[Held], workspace: &Workspace, cx: &mut Context<Workspace>) {
    let [first] = held else {
        let toast =
            Toast::new(ToastKind::Error, tr!("Some new names did not sync")).description(tr!(
                "Restricted notes traded names with others, and more people would read them. Ask \
                 someone who manages the vault to restrict the new places, or undo the change."
            ));
        workspace.show_toast(toast, cx);
        return;
    };
    let (from, to) = (name(&first.from).to_owned(), name(&first.to).to_owned());
    let title = tr!("“{from}” and “{to}” traded names");
    let toast = Toast::new(ToastKind::Error, title).description(tr!(
        "More people would read what was restricted, so this did not sync. Ask someone who \
         manages the vault to restrict “{to}”, or undo the change."
    ));
    let paths = VaultPath::parse(first.from.trim_end_matches('/'))
        .ok()
        .zip(VaultPath::parse(first.to.trim_end_matches('/')).ok())
        .filter(|_| first.is_whole);
    let toast = match paths {
        Some((one, other)) => {
            let (vault, workspace) = (workspace.vault().downgrade(), cx.weak_entity());
            toast.action(tr!("Undo"), move |_, cx| {
                let (vault, workspace) = (vault.clone(), workspace.clone());
                let paths = (one.clone(), other.clone());
                cx.spawn(async move |cx| {
                    if let Err(problem) = trade_back(paths, vault, cx).await {
                        let title = tr!("The names are not as they were").to_string();
                        show_problem(title, problem.to_string().into(), &workspace, cx);
                    }
                })
                .detach();
            })
        }
        None => toast,
    };
    workspace.show_toast(toast, cx);
}

/// A free name next to `path`.
fn between(path: &VaultPath, vault: &OpenVault) -> Option<VaultPath> {
    let (stem, extension) = match path.as_str().rsplit_once('.') {
        Some((stem, extension)) if !extension.contains('/') => (stem, format!(".{extension}")),
        _ => (path.as_str(), String::new()),
    };
    let names = (1..).map(|number| VaultPath::parse(&format!("{stem} {number}{extension}")));
    let mut names = names.map_while(Result::ok);
    names.find(|name| vault.files().entry(name).is_none())
}

async fn trade_back(
    (one, other): (VaultPath, VaultPath),
    vault: WeakEntity<OpenVault>,
    cx: &mut AsyncApp,
) -> Result<(), vault::Error> {
    let Some(vault) = vault.upgrade() else {
        return Ok(());
    };
    let Some(between) = vault.read_with(cx, |vault, _| between(&one, vault)) else {
        return Ok(());
    };
    for (from, to) in [(&one, &between), (&other, &one), (&between, &other)] {
        let (from, to) = (from.clone(), to.clone());
        vault
            .update(cx, |vault, cx| vault.rename(from, to, cx))
            .await?;
    }
    Ok(())
}
