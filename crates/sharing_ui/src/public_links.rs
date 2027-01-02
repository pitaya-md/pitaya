use std::{
    sync::Arc,
    time::{Duration, Instant, SystemTime},
};

use gpui::{
    App, AppContext, AsyncApp, Context, Entity, EntityId, EventEmitter, Global, SharedString, Task,
    WeakEntity,
};
use jiff::Timestamp;
use language::{Text, tr};
use plugin_ui::exported;
use rustc_hash::{FxHashMap, FxHashSet};
use sync::{ContentHash, SyncPath, SyncRules, UserId, VaultId, wire::FileVersion};
use sync_client::{Error, PublicLink, VaultFiles};
use sync_engine::{Activity, ActivityKind, Phase};
use sync_ui::{VaultSync, sentence, sharing_problem};
use vault::{Change, Origin, Revision, VaultEvent, VaultPath};
use workspace::{OpenVault, OpenVaultEvent, moved_path};

use crate::{
    held_links::{Authors, Hold, Standing, Standings, limited_place, missing_author},
    shared_page::{author_of, shared_page},
};

/// How long an uploaded note stays as it is before its page follows.
const PATIENCE: Duration = Duration::from_secs(3);
const RETRY: Duration = Duration::from_secs(60);
/// The server tells the time of a page in whole seconds.
const SECOND: Duration = Duration::from_secs(1);
/// How long the computer that uploaded a version has to bring the page up to date.
const TURN: Duration = Duration::from_secs(60);
const LOOK_AGAIN: Duration = Duration::from_secs(10);
/// How often the server is asked at most for the links that others made.
const LIST_AGE: Duration = Duration::from_secs(60);
const STANDINGS: &str = "public links";

#[derive(Default)]
struct AllLinks(FxHashMap<EntityId, Entity<PublicLinks>>);

impl Global for AllLinks {}

/// The page of this note is older than the note, and waits for a person.
pub(crate) struct PageBehind {
    pub link: String,
    pub note: VaultPath,
}

/// The pages of these notes no longer follow them until a person decides.
pub(crate) struct PagesHeld(pub Vec<PageHeld>);

pub(crate) struct PageHeld {
    pub link: String,
    pub note: VaultPath,
    pub hold: Hold,
}

/// The page of a note went away.
pub enum PageEnded {
    /// With the move of the note to this place.
    Moved(VaultPath),
    /// While the vault was not open, and the note is no longer at this place.
    Away(VaultPath),
}

/// The notes of one vault that are on the web. The computer that uploads a new version of one also
/// brings its page up to date.
///
/// A page follows its note by itself only while it has every version that this computer did not make
/// since the vault is open. Nobody here knows what happened before or on another computer: another
/// note can have taken the name. Only what this app wrote before it closed is known.
///
/// It also stops following when whoever published the note left the vault, or when other people can
/// open the note than before. A person on this computer decides then.
pub struct PublicLinks {
    open: WeakEntity<OpenVault>,
    sync: WeakEntity<VaultSync>,
    /// The vault on the server that the rest is about.
    vault: Option<VaultId>,
    /// Nothing until the server answered.
    links: Option<Vec<PublicLink>>,
    /// The notes whose links this version of the app does not understand.
    unreadable: Vec<String>,
    /// Whether the server has public links at all.
    is_offered: bool,
    log: Log,
    /// By link whose page follows its note, the last version from elsewhere that the page has.
    followed: FxHashMap<String, Option<SystemTime>>,
    /// The links that this computer followed at some time since the vault is open.
    trusted: FxHashSet<String>,
    /// The notes that this app changed, with what they had before and have now.
    written: FxHashMap<VaultPath, Written>,
    /// By link, since when its page lacks a version from elsewhere.
    late: FxHashMap<String, Instant>,
    /// The links that a person has to look at.
    behind: FxHashSet<String>,
    /// By link, the upload that its page has.
    published: FxHashMap<String, SystemTime>,
    /// By link, an upload that its page lacks.
    waiting: FxHashMap<String, SystemTime>,
    /// By link, why its page is older than the note.
    problems: FxHashMap<String, SharedString>,
    /// What the people of this computer know of each link. Nothing until it was read.
    standings: Option<Standings>,
    /// The links whose pages wait for a decision.
    held: FxHashMap<String, Hold>,
    authors: Authors,
    /// The links of whose authors nobody knows yet whether they left.
    unchecked: FxHashSet<String>,
    /// The links that were held at some time since the vault is open.
    told: FxHashSet<(String, Hold)>,
    /// By link of a note that left a limited folder, where the note went.
    leaving: FxHashMap<String, VaultPath>,
    /// By link, the new name of the place with limited access that its note is in.
    renamed: FxHashMap<String, String>,
    /// By link, the place where its note was when the vault was open before, until it is known
    /// whether the note is still there.
    away: FxHashMap<String, VaultPath>,
    explaining: Option<Task<()>>,
    /// Why the server did not say which notes are on the web.
    unreachable: Option<SharedString>,
    /// How many times this computer changed the list. An older answer of the server lacks that.
    changes: usize,
    asked_at: Option<Instant>,
    /// When a file got another name or went, as far as the list knows.
    moved: Option<SystemTime>,
    asking: Option<Task<()>>,
    following: Option<Task<()>>,
    /// Whether [`Self::following`] only waits until sync is done with a note.
    is_held: bool,
}

/// When the notes changed last, by path.
#[derive(Default)]
struct Log {
    uploads: FxHashMap<String, SystemTime>,
    /// The versions that came from elsewhere.
    arrivals: FxHashMap<String, SystemTime>,
}

#[derive(Clone, Copy)]
struct Written {
    before: ContentHash,
    now: ContentHash,
}

/// How a page compares with the versions of its note.
#[derive(Clone, Copy)]
enum Check {
    Follows,
    /// It lacks a version of another computer, which may still bring it.
    Lacks,
    /// It lacks a version that this computer made before it followed the note.
    Missed,
}

/// What became of one page.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Outcome {
    Done,
    /// Worth trying again later.
    Later,
    /// The note here is not what the server has, or sync is paused.
    Held,
}

impl PublicLinks {
    pub(crate) fn vault(&self) -> Option<Entity<OpenVault>> {
        self.open.upgrade()
    }

    pub fn of(open: &Entity<OpenVault>, cx: &mut App) -> Entity<Self> {
        let id = open.entity_id();
        if let Some(links) = cx.default_global::<AllLinks>().0.get(&id) {
            return links.clone();
        }
        let sync = VaultSync::of(open, cx);
        let links = cx.new(|cx| {
            cx.observe(&sync, |this: &mut Self, sync, cx| {
                this.follow_sync(&sync, cx)
            })
            .detach();
            cx.subscribe(open, |this: &mut Self, _, event, cx| match event {
                OpenVaultEvent::Moved { from, to } => this.follow_move(from, to, cx),
                OpenVaultEvent::Vault(event) => this.follow_writes(event, cx),
                _ => {}
            })
            .detach();
            cx.on_app_quit(Self::finish).detach();
            Self {
                open: open.downgrade(),
                sync: sync.downgrade(),
                vault: None,
                links: None,
                unreadable: Vec::new(),
                is_offered: false,
                log: Log::default(),
                followed: FxHashMap::default(),
                trusted: FxHashSet::default(),
                written: FxHashMap::default(),
                late: FxHashMap::default(),
                behind: FxHashSet::default(),
                published: FxHashMap::default(),
                waiting: FxHashMap::default(),
                problems: FxHashMap::default(),
                standings: None,
                held: FxHashMap::default(),
                authors: Authors::default(),
                unchecked: FxHashSet::default(),
                told: FxHashSet::default(),
                leaving: FxHashMap::default(),
                renamed: FxHashMap::default(),
                away: FxHashMap::default(),
                explaining: None,
                unreachable: None,
                changes: 0,
                asked_at: None,
                moved: None,
                asking: None,
                following: None,
                is_held: false,
            }
        });
        let all = &mut cx.default_global::<AllLinks>().0;
        all.insert(id, links.clone());
        cx.observe_release(open, move |_, cx| {
            cx.default_global::<AllLinks>().0.remove(&id);
        })
        .detach();
        links
    }

    /// Whether the server said yet which notes are on the web.
    pub fn is_known(&self) -> bool {
        self.links.is_some()
    }

    /// Why nobody knows which notes are on the web. Nothing while the server is asked.
    pub fn unreachable(&self) -> Option<&SharedString> {
        self.unreachable.as_ref()
    }

    pub fn is_offered(&self) -> bool {
        self.is_offered
    }

    pub fn link(&self, note: &VaultPath) -> Option<&PublicLink> {
        let mut links = self.links.iter().flatten();
        links.find(|link| link.path == note.as_str())
    }

    /// Whether the note has a link that this version of the app does not understand. A link without
    /// a name could be of any note.
    pub fn is_unreadable(&self, note: &VaultPath) -> bool {
        let mut unreadable = self.unreadable.iter();
        unreadable.any(|path| path.is_empty() || path == note.as_str())
    }

    /// Why the page of a link is older than the note.
    pub fn problem(&self, link: &PublicLink) -> Option<&SharedString> {
        self.problems.get(&link.id)
    }

    /// Whether the page waits until a person looks at the note.
    pub fn is_behind(&self, link: &PublicLink) -> bool {
        self.behind.contains(&link.id)
    }

    /// Why the page waits until a person decides whether the note stays on the web.
    pub fn hold(&self, link: &PublicLink) -> Option<Hold> {
        self.held.get(&link.id).copied()
    }

    /// Whether the page of the link with this id still waits for a person.
    pub(crate) fn waits(&self, link: &str) -> bool {
        self.links.iter().flatten().any(|known| known.id == link)
            && (self.behind.contains(link)
                || self.held.contains_key(link)
                || self.unchecked.contains(link))
    }

    /// The notes on the web that wait for a decision which this person can make.
    pub fn held(&self, cx: &App) -> Vec<(PublicLink, Hold)> {
        let Some(sync) = self.sync.upgrade() else {
            return Vec::new();
        };
        let sync = sync.read(cx);
        let held = self.links.iter().flatten().filter_map(|link| {
            let note = VaultPath::parse(&link.path).ok()?;
            let hold = self.hold(link).filter(|_| sync.can_write(&note))?;
            Some((link.clone(), hold))
        });
        held.collect()
    }

    /// The links that a member made.
    pub fn made_by<'a>(&'a self, member: &'a UserId) -> impl Iterator<Item = &'a PublicLink> {
        let links = self.links.iter().flatten();
        links.filter(move |link| link.created_by.as_ref() == Some(member))
    }

    /// Whether the page was seen to be older than the note. A new expiry would make it look current,
    /// because the server keeps one time for both.
    pub(crate) fn lacks_version(&self, link: &PublicLink) -> bool {
        self.is_behind(link) || self.hold(link).is_some() || self.late.contains_key(&link.id)
    }

    fn files(&self, cx: &App) -> Option<VaultFiles> {
        self.sync.upgrade()?.read(cx).files()
    }

    fn rules(&self, cx: &App) -> Option<SyncRules> {
        let sync = self.sync.upgrade()?;
        let preferences = sync.read(cx).linked_preferences()?.clone();
        Some(SyncRules::new(preferences))
    }

    fn settled_content(&self, path: SyncPath, cx: &App) -> Option<Task<Option<ContentHash>>> {
        Some(self.sync.upgrade()?.read(cx).settled_content(path, cx))
    }

    fn follow_sync(&mut self, sync: &Entity<VaultSync>, cx: &mut Context<Self>) {
        let vault = sync.read(cx).files().map(|files| files.vault().clone());
        if vault != self.vault {
            self.vault = vault;
            self.links = None;
            self.unreadable.clear();
            self.is_offered = false;
            self.log = Log::default();
            self.followed.clear();
            self.trusted.clear();
            self.late.clear();
            self.behind.clear();
            self.published.clear();
            self.waiting.clear();
            self.problems.clear();
            self.standings = None;
            self.held.clear();
            self.authors.clear();
            self.unchecked.clear();
            self.told.clear();
            self.leaving.clear();
            self.renamed.clear();
            self.away.clear();
            self.explaining = None;
            self.unreachable = None;
            self.asked_at = None;
            self.moved = None;
            self.asking = None;
            self.following = None;
            self.is_held = false;
            cx.notify();
        }
        if self.vault.is_none() {
            return;
        }
        if self.links.is_some() {
            self.judge(cx);
            if self.is_held {
                self.is_held = false;
                self.following = None;
            }
            self.follow_log(PATIENCE, cx);
            self.look_again(cx);
            self.look_for_ended(cx);
        } else if self.asking.is_none() {
            self.refresh(cx);
        }
    }

    /// Asks for the links that others made, unless the last answer is new.
    pub(crate) fn look_again(&mut self, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        let is_new = |at: Instant| now.duration_since(at) < LIST_AGE;
        if self.asking.is_none() && !self.asked_at.is_some_and(is_new) {
            self.refresh(cx);
        }
    }

    /// Asks the server again which notes are on the web.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let (Some(files), Some(sync)) = (self.files(cx), self.sync.upgrade()) else {
            return;
        };
        self.asked_at = Some(cx.background_executor().now());
        if self.unreachable.take().is_some() {
            cx.notify();
        }
        let changes = self.changes;
        let known = match self.standings {
            Some(_) => Task::ready(Ok(None)),
            None => sync.read(cx).remembered(STANDINGS, cx),
        };
        let members = sync.read(cx).members().iter();
        let members: FxHashSet<_> = members.map(|member| member.user_id.clone()).collect();
        let answer = cx.background_spawn(async move {
            if !files.client().capabilities()?.public_links {
                return Ok(None);
            }
            let links = match files.public_links() {
                Err(Error::NotFound) => return Ok(None),
                links => links?,
            };
            let missing = links.links.iter().filter_map(|link| {
                let author = link.created_by.as_ref()?;
                (!members.contains(author)).then_some((link, author))
            });
            let missing: Vec<_> = missing.collect();
            let mut authors = Authors::default();
            if !missing.is_empty() {
                let newer = files.overview()?;
                let checked = missing
                    .into_iter()
                    .map(|(link, author)| (author.clone(), missing_author(link, &newer).is_none()));
                authors.extend(checked);
            }
            Ok::<_, Error>(Some((links, authors)))
        });
        let answer = cx.background_spawn(async move {
            let known = known.await?;
            Ok::<_, SharedString>((known, answer.await.map_err(|error| sentence(&error))?))
        });
        self.asking = Some(cx.spawn(async move |this, cx| match answer.await {
            Ok((known, links)) => {
                this.update(cx, |this, cx| {
                    let standings = this
                        .standings
                        .get_or_insert_with(|| Standings::read(known.as_deref()));
                    if this.changes != changes {
                        return this.refresh(cx);
                    }
                    if this.links.is_none() && links.is_some() {
                        this.away = standings.limited_notes();
                    }
                    this.is_offered = links.is_some();
                    let (links, authors) = links.unwrap_or_default();
                    this.authors.extend(authors);
                    this.links = Some(links.links);
                    this.unreadable = links.unreadable;
                    this.asking = None;
                    this.take_written(cx);
                    this.tell_ended(cx);
                    this.judge(cx);
                    this.follow_log(PATIENCE, cx);
                    this.look_for_ended(cx);
                    cx.notify();
                })
                .ok();
            }
            Err(error) => {
                log::warn!("cannot tell which notes are on the web: {error}");
                this.update(cx, |this, cx| {
                    if this.links.is_none() {
                        this.unreachable = Some(error);
                        cx.notify();
                    }
                })
                .ok();
                cx.background_executor().timer(RETRY).await;
                this.update(cx, |this, cx| {
                    this.asking = None;
                    if this.links.is_none() {
                        this.refresh(cx);
                    }
                })
                .ok();
            }
        }));
    }

    /// Looks into the log of sync after a while, and goes on while a page waits for its note.
    fn follow_log(&mut self, wait: Duration, cx: &mut Context<Self>) {
        let has_links = self.links.as_ref().is_some_and(|links| !links.is_empty());
        if !has_links || self.following.is_some() {
            return;
        }
        self.following = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let log = this.update(cx, |this, cx| {
                let sync = this.sync.upgrade()?;
                Some(sync.read(cx).read_log(cx))
            });
            let Ok(Some(log)) = log else {
                return;
            };
            match log.await {
                Ok(log) => {
                    let checked = this.update(cx, |this, cx| {
                        this.read_log(&log, cx);
                        this.check_pages(cx)
                    });
                    let Ok(checked) = checked else {
                        return;
                    };
                    checked.await;
                }
                Err(error) => log::warn!("cannot tell which public pages are old: {error}"),
            }
            let due = this.update(cx, |this, _| this.due()).unwrap_or_default();
            let mut wait = PATIENCE;
            let mut is_held = false;
            for (link, upload) in due {
                let Ok(done) =
                    this.update(cx, |this, cx| this.publish_again(link, Some(upload), cx))
                else {
                    return;
                };
                match done.await {
                    Outcome::Done => {}
                    Outcome::Later => wait = RETRY,
                    Outcome::Held => {
                        wait = RETRY;
                        is_held = true;
                    }
                }
            }
            this.update(cx, |this, cx| {
                this.following = None;
                let is_unsure = this.unsure().next().is_some();
                let is_late = this.unsure().any(|link| this.late.contains_key(&link.id));
                if is_late {
                    wait = LOOK_AGAIN;
                } else if is_unsure {
                    wait = RETRY;
                }
                if is_unsure || !this.waiting.is_empty() {
                    this.is_held = is_held || is_unsure;
                    this.follow_log(wait, cx);
                }
            })
            .ok();
        }));
    }

    /// The links of which nobody knows whether their pages may follow.
    fn unsure(&self) -> impl Iterator<Item = &PublicLink> {
        let links = self.links.iter().flatten();
        links.filter(|link| {
            let is_known = self.followed.contains_key(&link.id) || self.behind.contains(&link.id);
            link.link.is_some() && !is_known && self.may_follow(link)
        })
    }

    /// Whether it is known that nobody has to decide about the page.
    fn may_follow(&self, link: &PublicLink) -> bool {
        let standings = self.standings.as_ref();
        standings.is_some_and(|known| known.has(&link.id))
            && self.hold(link).is_none()
            && !self.unchecked.contains(&link.id)
    }

    /// Holds the pages about which someone has to decide, and lets the others go on.
    fn judge(&mut self, cx: &mut Context<Self>) {
        let Some(sync) = self.sync.upgrade() else {
            return;
        };
        let sync = sync.read(cx);
        let (Some(links), Some(standings), Some(overview)) =
            (&self.links, &mut self.standings, sync.overview())
        else {
            return;
        };
        self.authors.retain(|author, _| {
            let mut members = overview.members.items.iter();
            !members.any(|member| member.user_id == *author)
        });
        self.unchecked.clear();
        let before = standings.clone();
        let mut held = FxHashMap::default();
        let mut new = Vec::new();
        for link in links {
            if missing_author(link, overview).is_some_and(|id| !self.authors.contains_key(id)) {
                self.unchecked.insert(link.id.clone());
                continue;
            }
            let Some(hold) = standings.judge(link, overview, &self.authors, &mut self.renamed)
            else {
                continue;
            };
            held.insert(link.id.clone(), hold);
            if self.told.insert((link.id.clone(), hold))
                && let Ok(note) = VaultPath::parse(&link.path)
                && sync.can_write(&note)
            {
                new.push(PageHeld {
                    link: link.id.clone(),
                    note,
                    hold,
                });
            }
        }
        standings.keep_only(links, &self.away);
        if *standings != before {
            sync.remember(STANDINGS, standings.write());
        }
        if held != self.held {
            self.held = held;
            cx.notify();
        }
        if !new.is_empty() {
            cx.emit(PagesHeld(new));
        }
        if !self.unchecked.is_empty() && self.asking.is_none() {
            self.refresh(cx);
        }
    }

    /// Someone here wants the note on the web as things are now.
    fn accept(&mut self, link: &PublicLink, cx: &App) {
        self.held.remove(&link.id);
        self.told.retain(|(id, _)| *id != link.id);
        let Some(sync) = self.sync.upgrade() else {
            return;
        };
        let sync = sync.read(cx);
        if let (Some(standings), Some(overview)) = (&mut self.standings, sync.overview()) {
            let seen = standings.seen(&link.id);
            standings.insert(&link.id, Standing::accepted(link, overview));
            standings.set_seen(&link.id, seen);
            sync.remember(STANDINGS, standings.write());
        }
    }

    /// The person hears elsewhere that the author of these notes leaves.
    pub(crate) fn author_leaves(&mut self, links: &[PublicLink]) {
        let told = links.iter().map(|link| (link.id.clone(), Hold::AuthorLeft));
        self.told.extend(told);
    }

    /// Lets a page that waited for a decision follow its note again.
    pub fn keep(&mut self, link: &PublicLink, cx: &mut Context<Self>) {
        self.accept(link, cx);
        self.is_held = false;
        self.following = None;
        self.follow_log(PATIENCE, cx);
        cx.notify();
    }

    fn follow_move(&mut self, from: &VaultPath, to: &VaultPath, cx: &App) {
        let Some(sync) = self.sync.upgrade() else {
            return;
        };
        let Some(overview) = sync.read(cx).overview() else {
            return;
        };
        if let Some(standings) = &self.standings {
            standings.follow_move(&mut self.renamed, (from, to), overview);
        }
        for link in self.links.iter().flatten() {
            let note = self.leaving.get(&link.id).cloned();
            let Some(note) = note.or_else(|| VaultPath::parse(&link.path).ok()) else {
                continue;
            };
            let Some(new) = moved_path(&note, from, to) else {
                continue;
            };
            let place = limited_place(overview, &link.path);
            if place.is_some() && place != limited_place(overview, new.as_str()) {
                self.leaving.insert(link.id.clone(), new);
            } else {
                self.leaving.remove(&link.id);
            }
        }
    }

    /// Tells of the notes whose links did not follow them out of a limited folder.
    fn tell_ended(&mut self, cx: &mut Context<Self>) {
        let links = self.links.iter().flatten();
        let live: FxHashMap<_, _> = links.map(|link| (&link.id, &link.path)).collect();
        let mut ended = Vec::new();
        self.leaving.retain(|id, note| match live.get(id) {
            Some(path) => path.as_str() != note.as_str(),
            None => {
                self.away.remove(id);
                ended.push(note.clone());
                false
            }
        });
        for note in ended {
            cx.emit(PageEnded::Moved(note));
        }
    }

    /// Tells of the pages that ended while the vault was not open, because their notes left. It waits
    /// until sync brought the changes of others. The server leaves out the links of notes that this
    /// person can no longer read, so only the page itself tells whether it ended.
    fn look_for_ended(&mut self, cx: &mut Context<Self>) {
        let (Some(files), Some(sync), Some(open)) =
            (self.files(cx), self.sync.upgrade(), self.open.upgrade())
        else {
            return;
        };
        let is_synced = sync.read(cx).status().phase == Phase::UpToDate;
        if self.away.is_empty() || self.explaining.is_some() || !is_synced {
            return;
        }
        let vault = open.read(cx).vault().clone();
        let away = self.away.clone();
        let explained = cx.background_spawn(async move {
            let ended = away.into_iter().map(|(link, note)| {
                let ended = match vault.stat(&note) {
                    Ok(_) => Ok(false),
                    Err(vault::Error::NotFound(_)) => {
                        files.has_page(&link).map(|has_page| !has_page)
                    }
                    Err(error) => {
                        log::warn!("cannot tell whether a public note is still there: {error}");
                        Ok(false)
                    }
                };
                (link, note, ended)
            });
            ended.collect::<Vec<_>>()
        });
        self.explaining = Some(cx.spawn(async move |this, cx| {
            let explained = explained.await;
            let mut is_waiting = false;
            this.update(cx, |this, cx| {
                for (link, note, ended) in explained {
                    let ended = match ended {
                        Ok(ended) => ended,
                        Err(error) => {
                            log::warn!("cannot tell whether a public page ended: {error}");
                            is_waiting = true;
                            continue;
                        }
                    };
                    if this.away.remove(&link).is_none() {
                        continue;
                    }
                    let sync = this.sync.upgrade();
                    if ended && sync.is_some_and(|sync| sync.read(cx).can_write(&note)) {
                        cx.emit(PageEnded::Away(note));
                    }
                }
                this.judge(cx);
            })
            .ok();
            if is_waiting {
                cx.background_executor().timer(RETRY).await;
            }
            this.update(cx, |this, cx| {
                this.explaining = None;
                if is_waiting {
                    this.look_for_ended(cx);
                }
            })
            .ok();
        }));
    }

    fn read_log(&mut self, activities: &[Activity], cx: &mut Context<Self>) {
        let mut log = Log::default();
        let mut moved = SystemTime::UNIX_EPOCH;
        for activity in activities {
            let changes = match activity.kind {
                ActivityKind::Uploaded => &mut log.uploads,
                ActivityKind::Downloaded
                | ActivityKind::Merged
                | ActivityKind::Conflicted
                | ActivityKind::Replaced
                | ActivityKind::Restored => &mut log.arrivals,
                ActivityKind::RenamedHere
                | ActivityKind::RenamedThere
                | ActivityKind::TrashedHere
                | ActivityKind::DeletedThere => {
                    moved = moved.max(activity.at);
                    continue;
                }
                _ => continue,
            };
            let at = changes.entry(activity.path.clone()).or_insert(activity.at);
            *at = activity.at.max(*at);
        }
        self.log = log;
        for link in self.links.iter().flatten() {
            let arrival = self.log.arrivals.get(&link.path).copied();
            if self
                .followed
                .get(&link.id)
                .is_some_and(|&known| known < arrival)
            {
                self.followed.remove(&link.id);
            }
        }
        let was_moved = self.moved.is_some_and(|known| known != moved);
        self.moved = Some(moved);
        if was_moved {
            self.refresh(cx);
        }
    }

    /// Lets the pages follow that have every version from elsewhere. The others wait, first for the
    /// computer that made the version, and then for a person.
    fn check_pages(&self, cx: &mut Context<Self>) -> Task<()> {
        let (Some(files), Some(open)) = (self.files(cx), self.open.upgrade()) else {
            return Task::ready(());
        };
        let vault = open.read(cx).vault().clone();
        let settled = self.unsure().filter_map(|link| {
            let path = link.path.parse::<SyncPath>().ok()?;
            let note = VaultPath::parse(&link.path).ok()?;
            let settled = self.settled_content(path.clone(), cx)?;
            let is_trusted = self.trusted.contains(&link.id);
            let standings = self.standings.as_ref();
            let seen = standings.and_then(|known| known.seen(&link.id));
            Some((link.id.clone(), path, note, settled, (is_trusted, seen)))
        });
        let settled: Vec<_> = settled.collect();
        let checked = cx.background_spawn(async move {
            let mut ready = Vec::new();
            for (id, path, note, settled, (is_trusted, seen)) in settled {
                let Some(settled) = settled.await else {
                    continue;
                };
                let blob = vault.read_bytes(&note);
                if blob.is_ok_and(|blob| ContentHash::of(&blob.bytes) == settled) {
                    let is_trusted = is_trusted || seen == Some(settled);
                    ready.push((id, path, settled, is_trusted));
                }
            }
            if ready.is_empty() {
                return Ok((Vec::new(), Vec::new()));
            }
            let device = files.client().device_id()?;
            let links = files.public_links()?.links;
            let mut checks = Vec::new();
            for (id, path, settled, is_trusted) in ready {
                let is_same = |link: &&PublicLink| link.id == id && link.path == path.as_str();
                let Some(link) = links.iter().find(is_same) else {
                    continue;
                };
                let versions = files.history(&path)?;
                let mut missing = versions.iter().filter(|version| lacks(link, version));
                let is_ours = |version: &FileVersion| version.device_id.as_ref() == Some(&device);
                let check = if is_trusted {
                    match missing.all(is_ours) {
                        true => Check::Follows,
                        false => Check::Lacks,
                    }
                } else if missing.clone().any(is_ours) {
                    Check::Missed
                } else if missing.next().is_some() {
                    Check::Lacks
                } else {
                    Check::Follows
                };
                let is_current = !versions.iter().any(|version| lacks(link, version));
                let unseen = (!is_trusted).then_some(settled);
                checks.push((link.clone(), check, is_current, unseen));
            }
            Ok::<_, Error>((links, checks))
        });
        cx.spawn(async move |this, cx| {
            let (links, checks) = match checked.await {
                Ok(checked) => checked,
                Err(error) => {
                    log::warn!("cannot compare the public pages with their notes: {error}");
                    return;
                }
            };
            this.update(cx, |this, cx| {
                let now = cx.background_executor().now();
                for link in links {
                    this.renew(link);
                }
                for (link, check, is_current, unseen) in checks {
                    let since = *this.late.entry(link.id.clone()).or_insert(now);
                    match check {
                        Check::Follows => {
                            this.follow(&link, is_current, unseen, cx);
                            continue;
                        }
                        Check::Lacks if now.duration_since(since) < TURN => continue,
                        Check::Lacks | Check::Missed => {}
                    }
                    this.late.remove(&link.id);
                    this.behind.insert(link.id.clone());
                    this.trusted.remove(&link.id);
                    this.remember_seen(&link.id, None, cx);
                    if let Ok(note) = VaultPath::parse(&link.path) {
                        let link = link.id;
                        cx.emit(PageBehind { link, note });
                    }
                }
                cx.notify();
            })
            .ok();
        })
    }

    /// The next start of the app has to know it too, because the last change of a note can be sent
    /// only then.
    fn remember_seen(&mut self, link: &str, seen: Option<ContentHash>, cx: &App) {
        if let Some(standings) = &mut self.standings
            && standings.set_seen(link, seen)
            && let Some(sync) = self.sync.upgrade()
        {
            sync.read(cx).remember(STANDINGS, standings.write());
        }
    }

    /// Keeps what the notes on the web have, as far as this app changed them or saw them change.
    fn follow_writes(&mut self, event: &VaultEvent, cx: &App) {
        match event {
            VaultEvent::Replaced { note, revision, .. } => {
                if let Some(before) = hash_of(*revision) {
                    let written = self.written.entry(note.clone());
                    let written = written.or_insert(Written {
                        before,
                        now: before,
                    });
                    if written.now != before {
                        *written = Written {
                            before,
                            now: before,
                        };
                    }
                }
            }
            VaultEvent::Changed {
                origin, changes, ..
            } => {
                for change in changes.iter() {
                    let Change::Modified { entry, revision } = change else {
                        continue;
                    };
                    let Some(now) = revision.and_then(hash_of) else {
                        continue;
                    };
                    if *origin == Origin::Local
                        && let Some(written) = self.written.get_mut(entry.path())
                    {
                        written.now = now;
                    }
                    let link = self.link(entry.path()).map(|link| link.id.clone());
                    if let Some(link) = link.filter(|link| self.trusted.contains(link)) {
                        self.remember_seen(&link, Some(now), cx);
                    }
                }
                self.take_written(cx);
            }
            _ => {}
        }
    }

    /// A note that this app changed from what it saw last is still the same note.
    fn take_written(&mut self, cx: &App) {
        let Some(links) = &self.links else {
            return;
        };
        let seen = links.iter().filter_map(|link| {
            let written = self.written.get(&VaultPath::parse(&link.path).ok()?)?;
            let seen = self.standings.as_ref()?.seen(&link.id)?;
            (seen == written.before).then(|| (link.id.clone(), written.now))
        });
        let seen: Vec<_> = seen.collect();
        self.written
            .retain(|_, written| written.now == written.before);
        for (link, now) in seen {
            self.remember_seen(&link, Some(now), cx);
        }
    }

    /// Keeps the last changes, which nobody told of when the app closes right after them.
    fn finish(&mut self, cx: &mut Context<Self>) -> impl Future<Output = ()> + use<> {
        if let Some(open) = self.open.upgrade() {
            let vault = open.read(cx).vault().clone();
            let links = self.links.iter().flatten();
            let links = links.filter(|link| self.trusted.contains(&link.id));
            let seen = links.filter_map(|link| {
                let blob = vault.read_bytes(&VaultPath::parse(&link.path).ok()?).ok()?;
                Some((link.id.clone(), ContentHash::of(&blob.bytes)))
            });
            for (link, seen) in seen.collect::<Vec<_>>() {
                self.remember_seen(&link, Some(seen), cx);
            }
        }
        // The answer comes once everything before it is written.
        let sync = self.sync.upgrade();
        let written = sync.map(|sync| sync.read(cx).remembered(STANDINGS, cx));
        async move {
            if let Some(written) = written
                && let Err(error) = written.await
            {
                log::debug!("the state of the public links was not kept: {error}");
            }
        }
    }

    fn follow(
        &mut self,
        link: &PublicLink,
        is_current: bool,
        content: Option<ContentHash>,
        cx: &App,
    ) {
        let id = &link.id;
        self.late.remove(id);
        self.behind.remove(id);
        self.trusted.insert(id.clone());
        if content.is_some() {
            self.remember_seen(id, content, cx);
        }
        let arrival = self.log.arrivals.get(&link.path).copied();
        self.followed.insert(id.clone(), arrival);
        if is_current && let Some(&upload) = self.log.uploads.get(&link.path) {
            self.published.insert(id.clone(), upload);
        }
    }

    /// The links whose notes were uploaded since their pages, and not again since the last look.
    fn due(&mut self) -> Vec<(PublicLink, SystemTime)> {
        let before = std::mem::take(&mut self.waiting);
        let mut due = Vec::new();
        for link in self.links.iter().flatten() {
            let Some(&upload) = self.log.uploads.get(&link.path) else {
                continue;
            };
            let is_followed = self.followed.contains_key(&link.id) && self.may_follow(link);
            if !is_followed || self.published.get(&link.id) == Some(&upload) {
                continue;
            }
            self.waiting.insert(link.id.clone(), upload);
            if before.get(&link.id) == Some(&upload) {
                due.push((link.clone(), upload));
            }
        }
        due
    }

    fn author(&self, cx: &App) -> Option<String> {
        let sync = self.sync.upgrade()?;
        let account = sync.read(cx).account()?.read(cx);
        let name = account.signed_in()?.display_name.as_ref()?.trim();
        (!name.is_empty()).then(|| name.to_owned())
    }

    /// Brings one page up to date with what the server has of the note, never with anything that did
    /// not sync. The page keeps its author, because nobody here chose to put their name on it.
    /// Without an `upload` of this computer, a person asked for it.
    fn publish_again(
        &self,
        link: PublicLink,
        upload: Option<SystemTime>,
        cx: &mut Context<Self>,
    ) -> Task<Outcome> {
        let (Some(files), Some(open)) = (self.files(cx), self.open.upgrade()) else {
            return Task::ready(Outcome::Later);
        };
        let path = link.path.parse::<SyncPath>();
        let (Ok(note), Ok(path)) = (VaultPath::parse(&link.path), path) else {
            return Task::ready(Outcome::Done);
        };
        let has_expired = |at: Timestamp| at <= Timestamp::now();
        let (Some(settled), Some(rules)) = (self.settled_content(path.clone(), cx), self.rules(cx))
        else {
            return Task::ready(Outcome::Held);
        };
        if link.expires_at.is_some_and(has_expired) {
            return Task::ready(Outcome::Held);
        }
        let vault = open.read(cx).vault().clone();
        let id = link.id.clone();
        let read = {
            let (vault, note) = (vault.clone(), note.clone());
            cx.background_spawn(async move {
                let Some(settled) = settled.await else {
                    return Ok(None);
                };
                let blob = vault.read_bytes(&note).map_err(|error| sentence(&error))?;
                if ContentHash::of(&blob.bytes) != settled {
                    return Ok(None);
                }
                let text = String::from_utf8(blob.bytes).map_err(|error| sentence(&error))?;
                Ok(Some((settled, Arc::<str>::from(text))))
            })
        };
        let published = async move |cx: &mut AsyncApp| {
            let (settled, text) = match read.await {
                Ok(Some(read)) => read,
                Ok(None) => return Ok(None),
                Err(problem) => return Err(problem),
            };
            let exported = cx.update(|cx| exported(&open, text.clone(), cx)).await;
            cx.background_spawn(async move {
                if upload.is_some() {
                    match is_last_from_here(&files, &path, settled) {
                        Ok(true) => {}
                        Ok(false) => return Ok(None),
                        Err(error) => return Ok(Some(Err(error))),
                    }
                }
                let author = match files.published_page(&link) {
                    Ok(page) => author_of(&page),
                    Err(error) => return Ok(Some(Err(error))),
                };
                let page = shared_page(&vault, &note, &text, &exported, author, &rules).map_err(
                    |error| {
                        log::warn!("a public page cannot be made: {error}");
                        sentence(&error)
                    },
                )?;
                Ok(Some(files.publish_again(&link, &page)))
            })
            .await
        };
        cx.spawn(async move |this, cx| {
            let published = published(cx).await;
            this.update(cx, |this, cx| {
                let problem = match published {
                    Ok(None) => return Outcome::Held,
                    Ok(Some(Ok(link))) => {
                        this.replace(link);
                        None
                    }
                    Ok(Some(Err(Error::NotFound))) => {
                        this.refresh(cx);
                        None
                    }
                    Ok(Some(Err(error))) if error.is_temporary() => {
                        log::warn!("a public page waits for the server: {error}");
                        return Outcome::Later;
                    }
                    Ok(Some(Err(error))) => {
                        log::warn!("a public page stays old: {error}");
                        Some(sharing_problem(&error))
                    }
                    Err(problem) => Some(problem),
                };
                this.waiting.remove(&id);
                if let Some(upload) = upload {
                    this.published.insert(id.clone(), upload);
                }
                match problem {
                    Some(problem) => {
                        this.problems.insert(id, problem);
                    }
                    None => {
                        this.problems.remove(&id);
                    }
                }
                cx.notify();
                Outcome::Done
            })
            .unwrap_or(Outcome::Done)
        })
    }

    /// Brings a page up to date that waited for a person, and lets it follow its note again.
    pub fn catch_up(
        &mut self,
        link: &PublicLink,
        cx: &mut Context<Self>,
    ) -> Task<Result<(), SharedString>> {
        if !self.is_behind(link) {
            return Task::ready(Ok(()));
        }
        let link = link.clone();
        let published = self.publish_again(link.clone(), None, cx);
        cx.spawn(async move |this, cx| match published.await {
            Outcome::Done => {
                this.update(cx, |this, cx| {
                    this.follow(&link, true, None, cx);
                    cx.notify();
                })
                .ok();
                Ok(())
            }
            Outcome::Later => Err(tr!("The server does not answer. Try again later.").into()),
            Outcome::Held => Err(tr!("Sync has to finish with this note first").into()),
        })
    }

    fn renew(&mut self, link: PublicLink) {
        let mut links = self.links.iter_mut().flatten();
        if let Some(known) = links.find(|known| known.id == link.id && known.path == link.path) {
            *known = link;
        }
    }

    fn replace(&mut self, link: PublicLink) {
        self.changes += 1;
        let links = self.links.get_or_insert_default();
        links.retain(|known| known.id != link.id && known.path != link.path);
        links.push(link);
    }

    /// Puts a note on the web, with what the user typed last.
    pub fn publish(
        &mut self,
        note: &VaultPath,
        cx: &mut Context<Self>,
    ) -> Task<Result<(), SharedString>> {
        const OFF: Text = tr!("Sync is off");
        let (Some(files), Some(open), Some(rules)) =
            (self.files(cx), self.open.upgrade(), self.rules(cx))
        else {
            return Task::ready(Err(OFF.into()));
        };
        let Ok(path) = note.as_str().parse::<SyncPath>() else {
            return Task::ready(Err(tr!("This note cannot sync").into()));
        };
        let author = self.author(cx);
        let read = note.clone();
        let vault = open.read(cx).vault().clone();
        let text = open.update(cx, |open, cx| {
            open.while_held(
                vec![note.clone()],
                move |vault| vault.read(&read).map(|note| note.text),
                cx,
            )
        });
        let note = note.clone();
        cx.spawn(async move |this, cx| {
            let text: Arc<str> = text.await.map_err(|error| sentence(&error))?;
            let content = ContentHash::of(text.as_bytes());
            let exported = cx.update(|cx| exported(&open, text.clone(), cx)).await;
            let page = cx.background_spawn(async move {
                shared_page(&vault, &note, &text, &exported, author, &rules)
            });
            let page = page.await.map_err(|error| sentence(&error))?;
            let link = cx.background_spawn(async move { files.publish(&path, &page, None) });
            let link = link.await.map_err(|error| match error {
                Error::NotFound => {
                    tr!("The server does not have this note yet. Try again when sync is done.")
                        .into()
                }
                error => sharing_problem(&error),
            })?;
            this.update(cx, |this, cx| {
                this.accept(&link, cx);
                this.follow(&link, true, Some(content), cx);
                this.replace(link);
                this.follow_log(PATIENCE, cx);
                cx.notify();
            })
            .map_err(|_| OFF.into())
        })
    }

    /// Changes until when a link works. Without a time it works until someone stops it.
    pub fn set_expiry(
        &mut self,
        link: &PublicLink,
        at: Option<Timestamp>,
        cx: &mut Context<Self>,
    ) -> Task<Result<(), SharedString>> {
        let id = link.id.clone();
        self.change(
            move |files| files.set_link_expiry(&id, at),
            |this, link| this.replace(link),
            cx,
        )
    }

    /// The link stops working for everyone.
    pub fn stop(
        &mut self,
        link: &PublicLink,
        cx: &mut Context<Self>,
    ) -> Task<Result<(), SharedString>> {
        let id = link.id.clone();
        let gone = id.clone();
        self.change(
            move |files| files.stop_publishing(&id),
            move |this, ()| {
                this.changes += 1;
                this.leaving.remove(&gone);
                this.held.remove(&gone);
                let links = this.links.iter_mut();
                for links in links {
                    links.retain(|known| known.id != gone);
                }
            },
            cx,
        )
    }

    fn change<R: Send + 'static>(
        &self,
        change: impl FnOnce(&VaultFiles) -> Result<R, Error> + Send + 'static,
        then: impl FnOnce(&mut Self, R) + 'static,
        cx: &mut Context<Self>,
    ) -> Task<Result<(), SharedString>> {
        let Some(files) = self.files(cx) else {
            return Task::ready(Err(tr!("Sync is off").into()));
        };
        let changed = cx.background_spawn(async move { change(&files) });
        cx.spawn(async move |this, cx| {
            let changed = changed.await;
            this.update(cx, |this, cx| match changed {
                Ok(changed) => {
                    then(this, changed);
                    cx.notify();
                    Ok(())
                }
                Err(error) => {
                    if matches!(error, Error::NotFound) {
                        this.refresh(cx);
                    }
                    Err(sharing_problem(&error))
                }
            })
            .unwrap_or(Ok(()))
        })
    }
}

impl EventEmitter<PageBehind> for PublicLinks {}
impl EventEmitter<PagesHeld> for PublicLinks {}
impl EventEmitter<PageEnded> for PublicLinks {}

fn hash_of(revision: Revision) -> Option<ContentHash> {
    revision.to_string().parse().ok()
}

/// Whether the page of a link is older than a version of its note.
fn lacks(link: &PublicLink, version: &FileVersion) -> bool {
    let at = version.created_at.as_ref();
    let at = at.and_then(|at| at.parse::<Timestamp>().ok());
    match (link.updated_at, at) {
        (Some(page), Some(at)) => page + SECOND < SystemTime::from(at),
        _ => true,
    }
}

/// Whether the server still has what this computer uploaded, and nothing newer from elsewhere.
fn is_last_from_here(
    files: &VaultFiles,
    path: &SyncPath,
    content: ContentHash,
) -> Result<bool, Error> {
    let device = files.client().device_id()?;
    let last = files.info(path)?;
    Ok(last
        .is_some_and(|last| last.checksum == Some(content) && last.last_device_id == Some(device)))
}
