use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use gpui::{App, AppContext, Context, Entity, EntityId, EventEmitter, Global, SharedString, Task};
use language::{Text, tr};
use properties::database::Preset;
use rustc_hash::FxHashMap;
use sync::{
    VaultId,
    wire::{TemplateAudience, TemplateKind, TemplateShare, TemplateStatus},
};
use sync_client::{Error, OutgoingTemplate, TemplateReaders, VaultFiles};
use sync_ui::{VaultSync, sentence, sharing_problem};
use templates::{
    Audience, Bundle, Library, NewTemplate, Remote, Share, ShareKey, SharedDatabase, SharedTemplate,
};
use templates_ui::{TemplatesEvent, VaultTemplates};
use vault::VaultPath;
use workspace::{OpenVault, OpenVaultEvent};

/// How long a template stays as it is before the team gets it.
const PATIENCE: Duration = Duration::from_secs(5);
const RETRY: Duration = Duration::from_secs(60);
/// How often a look at the window or at a list is a reason to ask the server again.
const FRESH: Duration = Duration::from_secs(10);
const MOST_PUBLIC: usize = 1024 * 1024;
const LONGEST_NAME: usize = 120;
const LONGEST_DESCRIPTION: usize = 2000;
const OFF: Text = tr!("Sync is off");

#[derive(Default)]
struct AllTeamTemplates(FxHashMap<EntityId, Entity<TeamTemplates>>);

impl Global for AllTeamTemplates {}

/// By the id of a share, its version and what that says. Nothing when this version of the app cannot
/// read it.
type Contents = FxHashMap<String, (u64, Option<Bundle>)>;

/// By the id of a note template of the vault, why the team does not get its changes.
type Problems = FxHashMap<String, Problem>;

#[derive(Clone, PartialEq)]
struct Problem {
    /// The content that the server refused. Nothing when it is not about the content.
    content: Option<NewTemplate>,
    text: SharedString,
}

/// The team does not get a template as it is now.
pub struct NotShared {
    pub name: SharedString,
    pub problem: SharedString,
}

/// Who the user wants to give a template to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reach {
    /// The members, or the group with this id.
    Team(Option<String>),
    Link,
    Market,
}

impl Reach {
    pub fn of(share: &TemplateShare) -> Self {
        match share.audience {
            TemplateAudience::Team => Self::Team(share.group_id.clone()),
            TemplateAudience::Link => Self::Link,
            TemplateAudience::Market => Self::Market,
        }
    }

    pub fn is_public(&self) -> bool {
        !matches!(self, Self::Team(_))
    }
}

/// A template as it leaves the vault.
#[derive(Clone, Debug)]
pub struct Draft {
    content: Bundle,
    json: Vec<u8>,
}

impl Draft {
    /// A template as the server and the other apps would read it.
    fn of_note(library: &Library, id: &str) -> Result<Self, SharedString> {
        let bundle = library.bundle(id).map_err(|error| sentence(&error))?;
        let draft = Self::new(&bundle)?;
        match draft.content {
            Bundle::Note(_) => Ok(draft),
            Bundle::Database(_) => Err(tr!("This is not a template of a note").into()),
        }
    }

    pub fn of_database(preset: Preset) -> Result<Self, SharedString> {
        Self::new(&Bundle::Database(preset))
    }

    /// Leaves out what the app would not read again, because it could not show that to the user.
    fn new(bundle: &Bundle) -> Result<Self, SharedString> {
        let json = bundle.to_json().map_err(|error| sentence(&error))?;
        let content = Bundle::parse(&json).map_err(|error| sentence(&error))?;
        let json = content.to_json().map_err(|error| sentence(&error))?;
        Ok(Self { content, json })
    }

    /// Exactly what is sent.
    pub fn json(&self) -> &[u8] {
        &self.json
    }

    pub fn content(&self) -> &Bundle {
        &self.content
    }

    /// Fails when the apps of strangers would refuse the template.
    pub fn check_public(&self) -> Result<(), SharedString> {
        if self.json.len() > MOST_PUBLIC {
            return Err(
                tr!("The template is too large to publish. The server takes up to 1 MB.").into(),
            );
        }
        Bundle::parse_public(&self.json)
            .map(drop)
            .map_err(|error| sentence(&error))
    }

    fn outgoing<'a>(&'a self, reach: &'a Reach) -> OutgoingTemplate<'a> {
        let (name, description, includes_samples) = match &self.content {
            Bundle::Note(note) => (&note.name, note.description.as_str(), false),
            Bundle::Database(preset) => (&preset.name, "", !preset.samples.is_empty()),
        };
        OutgoingTemplate {
            kind: kind_of(&self.content),
            name,
            description,
            readers: match reach {
                Reach::Team(group) => TemplateReaders::Team {
                    group_id: group.as_deref(),
                },
                Reach::Link => TemplateReaders::Link,
                Reach::Market => TemplateReaders::Market,
            },
            includes_samples,
            content: &self.json,
        }
    }
}

/// What the team of one vault shares. It brings the shared note templates of this vault up to date
/// after the user changes them. A shared database stays as it was, because its examples are notes
/// that were not written to be shared.
pub struct TeamTemplates {
    sync: Entity<VaultSync>,
    store: Entity<VaultTemplates>,
    /// The vault on the server that the rest is about.
    vault: Option<VaultId>,
    /// The ids of the groups of the vault. The server changes templates when one goes.
    groups: Vec<String>,
    seen: Option<Seen>,
    asked_at: Option<Instant>,
    asking: Option<Task<()>>,
    next: Option<Task<()>>,
    /// Whether something changed since the server was asked.
    is_due: bool,
}

#[derive(Clone, Default)]
struct Seen {
    is_offered: bool,
    /// What the team gets.
    shares: Vec<TemplateShare>,
    /// What people outside of the vault get, as far as this account may change it.
    public: Vec<TemplateShare>,
    /// What this vault shares.
    own: FxHashMap<ShareKey, Share>,
    contents: Contents,
    problems: Problems,
    /// The note templates of the vault, by id.
    names: FxHashMap<String, String>,
    /// Whether the server had no time for something.
    is_incomplete: bool,
}

impl EventEmitter<NotShared> for TeamTemplates {}

impl TeamTemplates {
    pub fn of(open: &Entity<OpenVault>, cx: &mut App) -> Entity<Self> {
        let id = open.entity_id();
        if let Some(known) = cx.default_global::<AllTeamTemplates>().0.get(&id) {
            return known.clone();
        }
        let (sync, store) = (VaultSync::of(open, cx), VaultTemplates::of(open, cx));
        let templates = cx.new(|cx| {
            cx.observe(&sync, |this: &mut Self, _, cx| this.follow_sync(cx))
                .detach();
            cx.subscribe(&store, |this: &mut Self, _, event, cx| match event {
                TemplatesEvent::Changed => this.ask_after(PATIENCE, cx),
                TemplatesEvent::Listed => this.refresh(cx),
                TemplatesEvent::Managed(_)
                | TemplatesEvent::Shown(_)
                | TemplatesEvent::Offered(_) => {}
            })
            .detach();
            cx.subscribe(open, |this: &mut Self, _, event, cx| {
                if let OpenVaultEvent::Moved { from, to } = event {
                    this.follow_move(from.clone(), to.clone(), cx);
                }
            })
            .detach();
            let mut this = Self {
                sync,
                store,
                vault: None,
                groups: Vec::new(),
                seen: None,
                asked_at: None,
                asking: None,
                next: None,
                is_due: false,
            };
            this.follow_sync(cx);
            this
        });
        let all = &mut cx.default_global::<AllTeamTemplates>().0;
        all.insert(id, templates.clone());
        cx.observe_release(open, move |_, cx| {
            cx.default_global::<AllTeamTemplates>().0.remove(&id);
        })
        .detach();
        templates
    }

    /// Whether the server said yet what the team shares.
    pub fn is_known(&self) -> bool {
        self.seen.is_some()
    }

    pub fn is_offered(&self) -> bool {
        self.seen.as_ref().is_some_and(|seen| seen.is_offered)
    }

    /// How the server keeps a template of this vault. Nothing when nobody shares it.
    pub fn share_of(&self, template: &ShareKey) -> Option<&TemplateShare> {
        let own = self.seen.as_ref()?.own.get(template)?;
        self.shared(&own.share_id)
    }

    /// What people outside of the vault get, as far as this account may change it.
    pub fn public(&self) -> &[TemplateShare] {
        self.seen.as_ref().map_or(&[], |seen| &seen.public)
    }

    /// Why the team does not get the changes of a template of this vault.
    pub fn problem(&self, template: &ShareKey) -> Option<&SharedString> {
        let ShareKey::Note(id) = template else {
            return None;
        };
        let problem = self.seen.as_ref()?.problems.get(id)?;
        Some(&problem.text)
    }

    pub fn shared(&self, id: &str) -> Option<&TemplateShare> {
        let seen = self.seen.as_ref()?;
        let mut shares = seen.shares.iter().chain(&seen.public);
        shares.find(|share| share.id == id)
    }

    fn follow_sync(&mut self, cx: &mut Context<Self>) {
        let files = self.sync.read(cx).files();
        let vault = files.map(|files| files.vault().clone());
        let groups = self.sync.read(cx).overview().map(|overview| {
            let groups = overview.groups.items.iter();
            groups.map(|group| group.id.clone()).collect::<Vec<_>>()
        });
        let groups = groups.unwrap_or_default();
        let has_other_groups = self.groups != groups;
        self.groups = groups;
        if vault == self.vault {
            if has_other_groups {
                self.ask(cx);
            }
            return;
        }
        self.vault = vault;
        self.seen = None;
        self.asking = None;
        self.next = None;
        self.is_due = false;
        self.store.update(cx, |store, cx| {
            store.set_team(Arc::default(), Arc::default(), cx);
        });
        self.ask(cx);
        cx.notify();
    }

    fn follow_move(&mut self, from: VaultPath, to: VaultPath, cx: &mut Context<Self>) {
        let library = self.store.read(cx).library().clone();
        let moved = cx.background_spawn(async move { library.move_shares(&from, &to) });
        cx.spawn(async move |this, cx| {
            if let Err(error) = moved.await {
                log::warn!("a moved database looks as if nobody shared it: {error}");
            }
            this.update(cx, Self::ask).ok();
        })
        .detach();
    }

    fn ask_after(&mut self, wait: Duration, cx: &mut Context<Self>) {
        self.next = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            this.update(cx, Self::ask).ok();
        }));
    }

    /// Asks the server again, unless it was asked a moment ago.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.asked_at.is_none_or(|at| at.elapsed() > FRESH) {
            self.ask(cx);
        }
    }

    /// Asks the server what the team shares, and gives it the changes of this vault.
    pub fn ask(&mut self, cx: &mut Context<Self>) {
        if self.asking.is_some() {
            self.is_due = true;
            return;
        }
        let Some(files) = self.sync.read(cx).files() else {
            return;
        };
        self.asked_at = Some(Instant::now());
        let library = self.store.read(cx).library().clone();
        let known = self.seen.clone().unwrap_or_default();
        let seen = cx.background_spawn(async move { look(&files, &library, known) });
        self.asking = Some(cx.spawn(async move |this, cx| {
            let seen = seen.await;
            this.update(cx, |this, cx| {
                this.asking = None;
                match seen {
                    Ok(seen) => this.take(seen, cx),
                    Err(error) => {
                        log::warn!("cannot tell which templates the team shares: {error}");
                        this.ask_after(RETRY, cx);
                    }
                }
                if std::mem::take(&mut this.is_due) {
                    this.ask(cx);
                }
            })
            .ok();
        }));
    }

    fn take(&mut self, seen: Seen, cx: &mut Context<Self>) {
        let known = self.seen.as_ref().map(|seen| &seen.problems);
        for (id, problem) in &seen.problems {
            if known.and_then(|known| known.get(id)) != Some(problem) {
                let name = seen.names.get(id).cloned().unwrap_or_default();
                log::warn!("the team does not get a template: {}", problem.text);
                cx.emit(NotShared {
                    name: name.into(),
                    problem: problem.text.clone(),
                });
            }
        }
        if seen.is_incomplete {
            self.ask_after(RETRY, cx);
        }
        let (templates, databases) = seen.team();
        self.store.update(cx, |store, cx| {
            store.set_team(templates.into(), databases.into(), cx);
        });
        self.seen = Some(seen);
        cx.notify();
    }

    /// What people get when a template of the vault is shared as it is now.
    pub fn draft(&self, template: &str, cx: &App) -> Task<Result<Draft, SharedString>> {
        let library = self.store.read(cx).library().clone();
        let id = template.to_owned();
        cx.background_spawn(async move { Draft::of_note(&library, &id) })
    }

    /// Shares a template of the vault with the members, or only with a group of them.
    pub fn share(
        &mut self,
        template: &str,
        group: Option<String>,
        cx: &mut Context<Self>,
    ) -> Task<Result<(), SharedString>> {
        let id = template.to_owned();
        self.change(
            move |files, library| {
                let draft = Draft::of_note(library, &id)?;
                share(
                    files,
                    library,
                    &ShareKey::Note(id),
                    &draft,
                    &Reach::Team(group),
                )
            },
            cx,
        )
    }

    /// Shares exactly what `draft` has. Only a template of a note that the team gets follows the
    /// later changes in the vault.
    pub fn share_draft(
        &mut self,
        key: ShareKey,
        draft: Arc<Draft>,
        reach: Reach,
        cx: &mut Context<Self>,
    ) -> Task<Result<(), SharedString>> {
        self.change(
            move |files, library| share(files, library, &key, &draft, &reach),
            cx,
        )
    }

    /// Stops sharing a template of this vault.
    pub fn stop(
        &mut self,
        key: ShareKey,
        cx: &mut Context<Self>,
    ) -> Task<Result<(), SharedString>> {
        self.change(
            move |files, library| {
                let share = library.share(&key).map_err(|error| sentence(&error))?;
                let Some(share) = share else {
                    return Ok(());
                };
                files
                    .stop_sharing_template(&share.share_id)
                    .map_err(|error| template_problem(&error))?;
                let forgotten = library.forget_share(&key, &share.share_id);
                forgotten.map_err(|error| sentence(&error))
            },
            cx,
        )
    }

    /// Stops sharing a template that this vault has no copy of.
    pub fn stop_shared(
        &mut self,
        id: &str,
        cx: &mut Context<Self>,
    ) -> Task<Result<(), SharedString>> {
        let id = id.to_owned();
        self.change(
            move |files, _| {
                let stopped = files.stop_sharing_template(&id);
                stopped.map_err(|error| template_problem(&error))
            },
            cx,
        )
    }

    /// Changes something on the server and reads again what the team shares.
    fn change(
        &self,
        change: impl FnOnce(&VaultFiles, &Library) -> Result<(), SharedString> + Send + 'static,
        cx: &mut Context<Self>,
    ) -> Task<Result<(), SharedString>> {
        let Some(files) = self.sync.read(cx).files() else {
            return Task::ready(Err(OFF.into()));
        };
        let library = self.store.read(cx).library().clone();
        let known = self.seen.clone().unwrap_or_default();
        let vault = files.vault().clone();
        let work = cx.background_spawn(async move {
            let changed = change(&files, &library);
            (changed, look(&files, &library, known))
        });
        cx.spawn(async move |this, cx| {
            let (changed, seen) = work.await;
            this.update(cx, |this, cx| {
                if this.vault.as_ref() != Some(&vault) {
                    return;
                }
                this.asking = None;
                match seen {
                    Ok(seen) => this.take(seen, cx),
                    Err(error) => {
                        log::warn!("cannot tell which templates the team shares: {error}");
                        this.ask_after(RETRY, cx);
                    }
                }
            })
            .ok();
            changed
        })
    }
}

impl Seen {
    /// The note templates that this vault does not have itself, and all databases.
    fn team(&self) -> (Vec<SharedTemplate>, Vec<SharedDatabase>) {
        let is_here = |share: &TemplateShare| {
            self.own
                .iter()
                .any(|(key, own)| own.share_id == share.id && matches!(key, ShareKey::Note(_)))
        };
        let (mut templates, mut databases) = (Vec::new(), Vec::new());
        for share in self.shares.iter().filter(|share| !is_here(share)) {
            let Some((_, Some(content))) = self.contents.get(&share.id) else {
                continue;
            };
            let remote = Remote {
                id: share.id.clone(),
                version: share.version.into(),
                shared_by: Some(share.owner_name.clone()).filter(|name| !name.is_empty()),
                group: share.group_name.clone(),
            };
            match content.clone() {
                Bundle::Note(new) => {
                    templates.push(SharedTemplate::new(remote, &share.updated_at, new));
                }
                Bundle::Database(preset) => databases.push(SharedDatabase { remote, preset }),
            }
        }
        (templates, databases)
    }
}

/// What a person reads when the server refuses a change of a shared template.
fn template_problem(error: &Error) -> SharedString {
    match error {
        Error::TooLarge => tr!(
            "The template is too large to share. The server takes up to 1 MB of compressed text."
        )
        .into(),
        Error::NoAccess(refused) if refused.code.as_deref() == Some("insufficient_role") => {
            tr!("Your role in this vault does not allow this").into()
        }
        Error::NotFound => tr!("Nobody shares this template any more").into(),
        error => sharing_problem(error),
    }
}

fn kind_of(content: &Bundle) -> TemplateKind {
    match content {
        Bundle::Note(_) => TemplateKind::Note,
        Bundle::Database(_) => TemplateKind::Database,
    }
}

fn share(
    files: &VaultFiles,
    library: &Library,
    key: &ShareKey,
    draft: &Draft,
    reach: &Reach,
) -> Result<(), SharedString> {
    if reach.is_public() {
        draft.check_public()?;
        let server = files.client().capabilities();
        if !server
            .map_err(|error| template_problem(&error))?
            .public_links
        {
            return Err(tr!("The server does not offer public links").into());
        }
    }
    let template = &draft.outgoing(reach);
    if template.name.trim().chars().count() > LONGEST_NAME {
        return Err(tr!("The name has more than {LONGEST_NAME} characters").into());
    }
    if template.description.trim().chars().count() > LONGEST_DESCRIPTION {
        return Err(tr!("The description has more than {LONGEST_DESCRIPTION} characters").into());
    }
    let known = library.share(key).map_err(|error| sentence(&error))?;
    let changed = known.map(|known| files.change_shared_template(&known.share_id, template));
    let (shared, is_new) = match changed {
        Some(Ok(shared)) => (shared, false),
        None | Some(Err(Error::NotFound)) => {
            let shared = files.share_template(template);
            (shared.map_err(|error| template_problem(&error))?, true)
        }
        Some(Err(error)) => return Err(template_problem(&error)),
    };
    let share = Share {
        share_id: shared.id.clone(),
        audience: match shared.audience {
            TemplateAudience::Team => Audience::Team,
            TemplateAudience::Link => Audience::Link,
            TemplateAudience::Market => Audience::Market,
        },
        link: files.client().template_link(&shared),
        group_id: shared.group_id,
    };
    let Err(error) = library.remember_share(key, &share) else {
        return Ok(());
    };
    let is_stopped = is_new
        && files
            .stop_sharing_template(&shared.id)
            .inspect_err(|error| {
                log::warn!("a template stays shared that this vault does not know of: {error}");
            })
            .is_ok();
    let problem = sentence(&error);
    if reach.is_public() && !is_stopped {
        return Err(tr!(
            "The template is public now, but this vault could not take note of that. You can \
             stop sharing it in Settings > People. {problem}"
        )
        .into());
    }
    Err(problem)
}

/// Reads what the team shares, then gives it the templates of this vault that changed.
fn look(files: &VaultFiles, library: &Library, known: Seen) -> Result<Seen, Error> {
    let shares = match files.shared_templates() {
        Err(error) if error.is_unknown_request() => return Ok(Seen::default()),
        shares => shares?,
    };
    let (public, mut shares): (Vec<_>, Vec<_>) =
        shares.into_iter().partition(TemplateShare::is_public);
    shares.retain(|share| share.status == TemplateStatus::Published);
    let mut seen = Seen {
        is_offered: true,
        public,
        contents: known.contents,
        ..Seen::default()
    };
    let is_there = |id: &String| shares.iter().any(|share| share.id == *id);
    seen.contents.retain(|id, _| is_there(id));
    for share in &shares {
        let is_known = |(version, _): &(u64, _)| *version == share.version;
        if seen.contents.get(&share.id).is_some_and(is_known) {
            continue;
        }
        seen.contents.remove(&share.id);
        let content = match files.template_content(&share.id) {
            Ok(json) => match Bundle::parse(&json) {
                Ok(content) if kind_of(&content) == share.kind => Some(content),
                Ok(_) => None,
                Err(error) => {
                    log::warn!("cannot read a template of the team: {error}");
                    None
                }
            },
            Err(Error::NotFound) => continue,
            Err(error) if error.is_temporary() => {
                seen.is_incomplete = true;
                continue;
            }
            Err(error) => {
                log::warn!("cannot open a template of the team: {error}");
                None
            }
        };
        seen.contents
            .insert(share.id.clone(), (share.version, content));
    }
    seen.shares = shares;
    let local = library.templates().and_then(|templates| {
        let shares = library.shares()?;
        Ok((templates, shares))
    });
    match local {
        Ok((templates, shares)) => {
            let named = templates.into_iter().map(|own| (own.id, own.name));
            seen.names.extend(named);
            for (key, share) in shares {
                match ShareKey::parse(&key) {
                    Some(ShareKey::Note(id)) if !seen.names.contains_key(&id) => {}
                    Some(key) => drop(seen.own.insert(key, share)),
                    None => {}
                }
            }
        }
        Err(error) => log::warn!("cannot tell which templates this vault shares: {error}"),
    }
    let own: Vec<_> = seen.own.clone().into_iter().collect();
    for (key, share) in own {
        let ShareKey::Note(id) = key else {
            continue;
        };
        if share.audience == Audience::Team
            && let Some(problem) = follow(files, library, &id, &share, &known.problems, &mut seen)
        {
            seen.problems.insert(id, problem);
        }
    }
    Ok(seen)
}

/// Gives the team a template of this vault as it is now, unless it has it. The share has to be what
/// the user chose.
fn follow(
    files: &VaultFiles,
    library: &Library,
    id: &str,
    chosen: &Share,
    known: &Problems,
    seen: &mut Seen,
) -> Option<Problem> {
    let place = seen
        .shares
        .iter()
        .position(|share| share.id == chosen.share_id)?;
    let share = &seen.shares[place];
    if share.group_id != chosen.group_id {
        let text = match (&share.group_id, &share.group_name) {
            (Some(_), Some(group)) => {
                tr!("It is now shared with {group}. Share it again to go on.")
            }
            (Some(_), None) => {
                tr!("It is now shared with another group. Share it again to go on.").to_string()
            }
            (None, _) => tr!(
                "Its group is gone, so everyone in the vault can use it. Share it again, or stop \
                 sharing it."
            )
            .to_string(),
        };
        return Some(Problem {
            content: None,
            text: text.into(),
        });
    }
    let (version, there) = seen.contents.get(&share.id)?;
    let Some(Bundle::Note(there)) = there else {
        return None;
    };
    let draft = match Draft::of_note(library, id) {
        Ok(draft) => draft,
        Err(text) => {
            return Some(Problem {
                content: None,
                text,
            });
        }
    };
    let Bundle::Note(content) = draft.content else {
        return None;
    };
    if *there == content || *version != share.version {
        return None;
    }
    if let Some(problem) = known.get(id)
        && problem.content.as_ref() == Some(&content)
    {
        return Some(problem.clone());
    }
    let is_chosen = library.share(&ShareKey::Note(id.to_owned()));
    if !is_chosen.is_ok_and(|now| now.as_ref() == Some(chosen)) {
        return None;
    }
    let group = chosen.group_id.as_deref();
    match files.update_shared_template(&share.id, TemplateKind::Note, group, &draft.json) {
        Ok(updated) => {
            let version = (updated.version, Some(Bundle::Note(content)));
            seen.contents.insert(updated.id.clone(), version);
            seen.shares[place] = updated;
            None
        }
        Err(Error::NotFound) => {
            seen.is_incomplete = true;
            None
        }
        Err(error) if error.is_temporary() => {
            log::warn!("the team waits for a template: {error}");
            seen.is_incomplete = true;
            None
        }
        Err(error) => Some(Problem {
            content: Some(content),
            text: template_problem(&error),
        }),
    }
}
