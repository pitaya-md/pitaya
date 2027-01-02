use std::{collections::BTreeSet, time::Duration};

use database_ui::is_database_note;
use gpui::{
    App, AppContext, ClipboardItem, Context, DismissEvent, Entity, EventEmitter, FocusHandle,
    Focusable, InteractiveElement, IntoElement, ParentElement, Render, SharedString, Subscription,
    Task, WeakEntity, Window, div,
};
use jiff::Timestamp;
use language::{Text, tr};
use plugin_ui::{Plugins, code_languages};
use settings_ui::{SettingsRow, SettingsSection};
use sync::{SyncRules, wire::VaultOverview};
use sync_client::PublicLink;
use sync_ui::{
    VaultSync,
    form::{button, confirm, time},
};
use ui::{ModalKind, PopUpButton, Switch, Toast, ToastKind};
use vault::VaultPath;
use workspace::{OpenVault, Workspace};

use crate::{NotChanged, PublicLinks, dialog};

const WIDTH: f32 = 560.;
const READERS: Text = tr!(
    "Anyone with the link can read a copy of the note and its pictures in a browser, without an \
     account. The page shows your name and the tags of the note, but no other properties and no \
     comments. The link contains the key, so the server cannot read the copy."
);
const DAY: Duration = Duration::from_secs(24 * 60 * 60);
/// Each with its number of days.
const EXPIRIES: [(Text, Option<u32>); 4] = [
    (tr!("Never"), None),
    (tr!("In 1 Day"), Some(1)),
    (tr!("In 7 Days"), Some(7)),
    (tr!("In 30 Days"), Some(30)),
];

/// Whether this account may put a note on the web. The server decides in the end.
pub(crate) fn can_publish(sync: &VaultSync, note: &VaultPath) -> bool {
    let is_allowed = |overview: &VaultOverview| overview.settings.allow_public_links;
    note.is_markdown() && sync.overview().is_some_and(is_allowed) && sync.can_write(note)
}

/// Puts a note on the web, and shows its link.
pub struct PublishView {
    links: Entity<PublicLinks>,
    sync: WeakEntity<VaultSync>,
    plugins: Option<Entity<Plugins>>,
    note: VaultPath,
    is_database: bool,
    /// Whether it is a part of another dialog, which has a title and the way out.
    is_part: bool,
    /// The languages of the code blocks in the note.
    languages: BTreeSet<String>,
    problem: Option<SharedString>,
    is_running: bool,
    focus: FocusHandle,
    _changes: Vec<Subscription>,
    _reading: Option<Task<()>>,
}

impl PublishView {
    pub fn open(workspace: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>) {
        let target = workspace.target(window, cx);
        let Some(note) = target.filter(VaultPath::is_markdown) else {
            let toast = Toast::new(ToastKind::Info, tr!("Open the note to publish first"));
            return workspace.show_toast(toast, cx);
        };
        Self::open_note(workspace, note, window, cx);
    }

    pub(crate) fn open_note(
        workspace: &mut Workspace,
        note: VaultPath,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) {
        let open = workspace.vault().clone();
        let sync = VaultSync::of(&open, cx);
        if sync.read(cx).overview().is_none() {
            let toast = Toast::new(ToastKind::Info, tr!("This vault does not sync"))
                .description(tr!("Turn on sync in the settings to publish a note."));
            return workspace.show_toast(toast, cx);
        }
        let links = PublicLinks::of(&open, cx);
        let is_database = is_database_note(&note, &open, cx);
        let view = cx.new(|cx| Self {
            is_database,
            ..Self::new(links, &sync, note, cx)
        });
        workspace.open_modal(ModalKind::Dialog, tr!("Publish to web"), view, window, cx);
    }

    pub fn new(
        links: Entity<PublicLinks>,
        sync: &Entity<VaultSync>,
        note: VaultPath,
        cx: &mut Context<Self>,
    ) -> Self {
        links.update(cx, PublicLinks::refresh);
        let vault = links.read(cx).vault();
        let reading = vault
            .as_ref()
            .map(|vault| Self::read_languages(vault, note.clone(), cx));
        let plugins = vault.map(|vault| Plugins::of(&vault, cx));
        let mut changes = vec![
            cx.observe(&links, |_, _, cx| cx.notify()),
            cx.observe(sync, |_, _, cx| cx.notify()),
        ];
        changes.extend(
            plugins
                .iter()
                .map(|plugins| cx.observe(plugins, |_, _, cx| cx.notify())),
        );
        Self {
            _changes: changes,
            _reading: reading,
            plugins,
            links,
            sync: sync.downgrade(),
            note,
            is_database: false,
            is_part: false,
            languages: BTreeSet::new(),
            problem: None,
            is_running: false,
            focus: cx.focus_handle(),
        }
    }

    /// For another dialog about the same note.
    pub(crate) fn part(open: &Entity<OpenVault>, note: VaultPath, cx: &mut App) -> Entity<Self> {
        let (links, sync) = (PublicLinks::of(open, cx), VaultSync::of(open, cx));
        let is_database = is_database_note(&note, open, cx);
        cx.new(|cx| Self {
            is_database,
            is_part: true,
            ..Self::new(links, &sync, note, cx)
        })
    }

    fn read_languages(
        vault: &Entity<OpenVault>,
        note: VaultPath,
        cx: &mut Context<Self>,
    ) -> Task<()> {
        let languages = vault.update(cx, |open, cx| {
            open.while_held(
                vec![note.clone()],
                move |vault| vault.read(&note).map(|note| code_languages(&note.text)),
                cx,
            )
        });
        cx.spawn(async move |this, cx| {
            let languages = match languages.await {
                Ok(languages) => languages,
                Err(error) => return log::warn!("a note to publish cannot be read: {error}"),
            };
            this.update(cx, |this, cx| {
                this.languages = languages;
                cx.notify();
            })
            .ok();
        })
    }

    /// What the page leaves as text, although a plugin draws it in the app.
    pub fn left_as_text(&self, cx: &App) -> Option<String> {
        let plugins = self.plugins.as_ref()?.read(cx);
        let languages = self.languages.iter();
        let drawn: Vec<_> = languages
            .filter(|language| plugins.draw_code(language))
            .map(String::as_str)
            .collect();
        let (last, others) = drawn.split_last()?;
        let names = match others {
            [] => (*last).to_owned(),
            others => tr!("{names} and {last}", names = others.join(", ")),
        };
        Some(tr!(
            "The page shows the {names} blocks of this note as text, not what a plugin makes of \
             them"
        ))
    }

    fn run(
        &mut self,
        change: impl FnOnce(
            &mut PublicLinks,
            &mut Context<PublicLinks>,
        ) -> Task<Result<(), SharedString>>,
        cx: &mut Context<Self>,
    ) {
        if self.is_running {
            return;
        }
        self.problem = None;
        let changed = self.links.update(cx, change);
        self.is_running = true;
        let links = self.links.clone();
        cx.spawn(async move |this, cx| {
            let problem = changed.await.err();
            let shown = this.update(cx, |this, cx| {
                this.is_running = false;
                this.problem = problem.clone();
                cx.notify();
            });
            if let (Err(_), Some(problem)) = (shown, problem) {
                links.update(cx, |_, cx| cx.emit(NotChanged(problem)));
            }
        })
        .detach();
        cx.notify();
    }

    fn toggle(&mut self, is_on: bool, window: &mut Window, cx: &mut Context<Self>) {
        let note = self.note.clone();
        if is_on {
            return self.run(|links, cx| links.publish(&note, cx), cx);
        }
        let Some(link) = self.links.read(cx).link(&note).cloned() else {
            return;
        };
        let answer = confirm(
            tr!("Stop publishing this note?"),
            tr!(
                "The link stops working for everyone. If you publish the note again, it gets \
                 another link."
            ),
            tr!("Stop Publishing").as_str(),
            window,
            cx,
        );
        cx.spawn(async move |this, cx| {
            if answer.await {
                this.update(cx, |this, cx| {
                    this.run(|links, cx| links.stop(&link, cx), cx)
                })
                .ok();
            }
        })
        .detach();
    }

    fn held_row(&self, link: &PublicLink, cx: &mut Context<Self>) -> Option<SettingsRow> {
        let hold = self.links.read(cx).hold(link)?;
        let link = link.clone();
        let keep = cx.listener(move |this, (): &(), _, cx| {
            this.links.update(cx, |links, cx| links.keep(&link, cx));
        });
        let keep = move |window: &mut Window, cx: &mut App| keep(&(), window, cx);
        let row = SettingsRow::new("publish.held", tr!("Should this note stay on the web?"))
            .description(tr!(
                "{reason}. Until you decide, the page does not follow the note.",
                reason = hold.reason()
            ))
            .child(button(
                "publish.keep",
                tr!("Keep Publishing"),
                true,
                self.is_running,
                keep,
            ));
        Some(row)
    }

    fn behind_row(&self, link: &PublicLink, cx: &mut Context<Self>) -> Option<SettingsRow> {
        let links = self.links.read(cx);
        if !links.is_behind(link) || links.hold(link).is_some() {
            return None;
        }
        let link = link.clone();
        let update = cx.listener(move |this, (): &(), _, cx| {
            this.run(|links, cx| links.catch_up(&link, cx), cx);
        });
        let update = move |window: &mut Window, cx: &mut App| update(&(), window, cx);
        let row = SettingsRow::new("publish.behind", tr!("The page is older than the note"))
            .description(tr!(
                "Check that this is still the note to publish, then update its page"
            ))
            .child(button(
                "publish.update",
                tr!("Update Page"),
                true,
                self.is_running,
                update,
            ));
        Some(row)
    }

    fn link_rows(&self, link: &PublicLink, cx: &Context<Self>) -> [SettingsRow; 2] {
        let row = SettingsRow::new("publish.link", tr!("Link"));
        let row = match &link.link {
            None => row.problem(Some(tr!("This version of the app cannot read the link"))),
            Some(shown) => {
                let (copied, opened) = (shown.clone(), shown.clone());
                let copy = move |_: &mut Window, cx: &mut App| {
                    cx.write_to_clipboard(ClipboardItem::new_string(copied.expose().to_owned()));
                };
                let open = move |_: &mut Window, cx: &mut App| cx.open_url(opened.expose());
                let links = self.links.read(cx);
                let row = match links.is_behind(link) || links.hold(link).is_some() {
                    true => row,
                    false => row.description(tr!(
                        "The page follows the note a few seconds after each sync"
                    )),
                };
                row.problem(links.problem(link).cloned())
                    .child(button("publish.open", tr!("Open"), false, false, open))
                    .child(button("publish.copy", tr!("Copy Link"), true, false, copy))
            }
        };
        let until = link.expires_at.map(|at| tr!("On {date}", date = time(at)));
        let known = usize::from(until.is_some());
        let names = EXPIRIES.iter().map(|(name, _)| SharedString::from(*name));
        let choices: Vec<_> = until
            .map(SharedString::from)
            .into_iter()
            .chain(names)
            .collect();
        let is_disabled = self.links.read(cx).lacks_version(link);
        let (this, link) = (cx.weak_entity(), link.clone());
        let expiry = PopUpButton::new("publish.expiry", tr!("Expires"), choices, 0)
            .disabled(is_disabled)
            .on_select(move |index, _, cx| {
                let chosen = index
                    .checked_sub(known)
                    .and_then(|index| EXPIRIES.get(index));
                let Some((_, days)) = chosen else {
                    return;
                };
                let at = days.map(|days| Timestamp::now() + DAY * days);
                let link = link.clone();
                this.update(cx, |this, cx| {
                    this.run(|links, cx| links.set_expiry(&link, at, cx), cx);
                })
                .ok();
            });
        [
            row,
            SettingsRow::new("publish.expires", tr!("Expires")).child(expiry),
        ]
    }

    /// Why the note cannot go on the web.
    fn obstacle(&self, cx: &App) -> Option<SharedString> {
        let links = self.links.read(cx);
        let sync = self.sync.upgrade()?;
        let sync = sync.read(cx);
        let settings = sync.overview().map(|overview| &overview.settings);
        let is_excluded = sync.linked_preferences().is_some_and(|preferences| {
            SyncRules::new(preferences.clone()).excludes_path(self.note.as_str())
        });
        if !links.is_known() {
            let state = match links.unreachable() {
                Some(_) => Some(tr!("The app cannot tell whether this note is on the web").into()),
                None if sync.is_running() => None,
                None => sync.summary().map(|summary| summary.text),
            };
            return Some(state.unwrap_or_else(|| tr!("Waiting for the server…").into()));
        }
        let obstacle = if links.is_unreadable(&self.note) {
            Some(tr!(
                "This version of the app cannot tell whether this note is on the web"
            ))
        } else if !links.is_offered() {
            Some(tr!("The server does not offer public links"))
        } else if settings.is_none_or(|settings| !settings.allow_public_links) {
            Some(tr!(
                "The owner or an admin can allow public links in the People settings"
            ))
        } else if !sync.can_write(&self.note) {
            Some(tr!("You can read this note but not change it"))
        } else if is_excluded {
            Some(tr!("This note is excluded from sync"))
        } else {
            None
        };
        obstacle.map(Into::into)
    }
}

impl EventEmitter<DismissEvent> for PublishView {}

impl Focusable for PublishView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for PublishView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let links = self.links.read(cx);
        let link = links.link(&self.note).cloned();
        let is_unknown = !links.is_known() || (link.is_none() && links.is_unreadable(&self.note));
        let obstacle = self.obstacle(cx);
        let is_blocked = self.is_running || (link.is_none() && obstacle.is_some());
        let unreachable = links.unreachable().cloned();
        let retry = unreachable.is_some().then(|| {
            let links = self.links.clone();
            button(
                "publish.retry",
                tr!("Try Again"),
                false,
                false,
                move |_, cx| {
                    links.update(cx, PublicLinks::refresh);
                },
            )
        });
        let this = cx.weak_entity();
        let label = match self.is_part {
            true => tr!("Public Link"),
            false => tr!("Publish to Web"),
        };
        let switch = Switch::new("publish.switch", label, link.is_some())
            .hide_label()
            .disabled(is_blocked)
            .on_toggle(move |is_on, window, cx| {
                this.update(cx, |this, cx| this.toggle(is_on, window, cx))
                    .ok();
            });
        let switch = div()
            .debug_selector(|| "publish.switch".into())
            .child(switch);
        let row = SettingsRow::new("publish.row", label)
            .problem(self.problem.clone().or(unreachable))
            .children(retry)
            .children((!is_unknown).then_some(switch));
        let row = match obstacle {
            Some(obstacle) => row.description(obstacle),
            None if self.is_running => row.description(tr!("Waiting for the server…")),
            None if self.is_database => row.description(tr!(
                "The page has the text of this note, but not the table or the notes in it"
            )),
            None => match self.left_as_text(cx) {
                Some(warning) => row.description(warning),
                None => row,
            },
        };
        let behind = link.as_ref().and_then(|link| self.behind_row(link, cx));
        let held = link.as_ref().and_then(|link| self.held_row(link, cx));
        let rows = link.map(|link| self.link_rows(&link, cx));
        let plugins = self.plugins.as_ref();
        let footer = match plugins.is_some_and(|plugins| plugins.read(cx).change_pages()) {
            true => tr!("{READERS} The page also shows what your plugins change in this note."),
            false => READERS.to_string(),
        };
        let section = SettingsSection::untitled()
            .child(row)
            .children(held)
            .children(behind)
            .children(rows.into_iter().flatten())
            .footer(footer);
        let page = div()
            .id("publish")
            .track_focus(&self.focus)
            .debug_selector(|| "publish".into());
        if self.is_part {
            return page.child(section);
        }
        let name = self.note.split_extension().0.to_owned();
        page.child(
            dialog::body(WIDTH)
                .child(dialog::header(tr!("Publish to Web"), cx).detail(name))
                .child(section),
        )
    }
}
