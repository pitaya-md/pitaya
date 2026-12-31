use std::{
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

use date_picker::today;
use gpui::{App, AppContext, Context, Entity, Subscription, Task};
use jiff::{Zoned, tz::TimeZone};
use live_index::LiveIndex;
use markdown::{FrontmatterError, Patch, PatchError, PropertyChange, Value, patch_frontmatter};
use note_edit::{EditError, edit_note};
use notes_index::{Note, NoteFile, Snapshot};
use properties::{
    NoteEvent, NoteSource, PropertyMap, ResolvedProperty, VaultSchema,
    database::{
        ConfigError, Database, DatabaseConfig, DatabaseNote, Environment, Evaluation, GroupKey,
        Row, RowId, View, database_note_path, is_row_path, reorder_titles, row_title,
    },
    system_changes, system_value,
};
use property_ui::{PropertyEditError, ValueContext, ValueEdit, edit_property};
use vault::{FileName, NameError, VaultPath};
use workspace::{OpenVault, OpenVaultEvent};

pub(crate) const DATABASE_KEY: &str = "database";
const NEW_ROW: &str = "Untitled.md";
/// After more changes than this at once, the view is evaluated again.
const MOST_STEPS: usize = 64;

#[derive(Debug, thiserror::Error)]
pub enum SettingsError {
    #[error("the note is not a database any more")]
    NotADatabase,
    #[error(transparent)]
    Config(#[from] ConfigError),
    #[error(transparent)]
    Patch(#[from] PatchError),
}

#[derive(Debug, thiserror::Error)]
pub enum NewRowError {
    #[error("the database is still being read")]
    NotReady,
    #[error(transparent)]
    Name(#[from] NameError),
    #[error(transparent)]
    Patch(#[from] PatchError),
    #[error(transparent)]
    Frontmatter(#[from] FrontmatterError),
    #[error(transparent)]
    Vault(#[from] vault::Error),
}

/// Where a new row goes and what it starts with.
#[derive(Clone, Debug, Default)]
pub struct NewRow {
    pub group: Option<GroupKey>,
    /// The id of a row template.
    pub template: Option<String>,
    pub properties: PropertyMap,
}

/// The rows of a database that shows, as one of its views has them. It follows the notes, their
/// settings and the schema of the vault.
pub struct OpenDatabase {
    vault: Entity<OpenVault>,
    folder: VaultPath,
    /// The note that has the settings.
    note: VaultPath,
    context: ValueContext,
    state: State,
    /// The id of the view that shows. A database that opens without one gets it from its settings,
    /// and keeps it when they change.
    view: Option<String>,
    search: String,
    settings: Option<Arc<Note>>,
    /// The notes in the state that the rows have, by path.
    seen: Vec<(VaultPath, Arc<Note>)>,
    _subscriptions: [Subscription; 2],
}

enum State {
    /// The index does not know the note yet, or the rows are being sorted for the first time.
    Loading {
        _read: Task<()>,
        /// The schema, the day or the user changed meanwhile.
        is_old: bool,
    },
    NotADatabase,
    Ready(Box<Ready>),
}

pub struct Ready {
    pub database: Database,
    pub evaluation: Evaluation,
    /// Why the settings are not complete.
    pub error: Option<ConfigError>,
}

enum RowChange {
    Put(Row),
    Remove(VaultPath),
}

impl Ready {
    fn new(
        settings: DatabaseNote,
        rows: Vec<Row>,
        environment: Environment,
        view: Option<&str>,
        search: &str,
    ) -> Option<Self> {
        let database = Database::new(settings.config, rows, environment);
        let evaluation = evaluate(&database, view, search)?;
        Some(Self {
            database,
            evaluation,
            error: settings.error,
        })
    }

    pub fn view(&self) -> &View {
        self.evaluation.view()
    }

    /// The property that groups the rows of the view.
    pub fn group_key(&self) -> Option<&str> {
        self.database.group_key(self.view())
    }

    pub(crate) fn can_change_group(&self) -> bool {
        let key = self.group_key();
        key.is_some_and(|key| !self.database.is_read_only(key))
    }

    pub(crate) fn path(&self, row: RowId) -> Option<VaultPath> {
        VaultPath::parse(&self.database.row(row)?.path).ok()
    }

    fn evaluate(&mut self, view: Option<&str>, search: &str) {
        if let Some(evaluation) = evaluate(&self.database, view, search) {
            self.evaluation = evaluation;
        }
    }

    fn apply(&mut self, change: RowChange) {
        let change = match change {
            RowChange::Put(row) => Some(self.database.upsert(row)),
            RowChange::Remove(path) => self.database.remove(path.as_str()),
        };
        if let Some(change) = change {
            self.evaluation.apply(&self.database, &change);
        }
    }

    fn apply_all(&mut self, changes: Vec<RowChange>, view: Option<&str>, search: &str) {
        if changes.len() <= MOST_STEPS {
            return changes.into_iter().for_each(|change| self.apply(change));
        }
        for change in changes {
            match change {
                RowChange::Put(row) => drop(self.database.upsert(row)),
                RowChange::Remove(path) => drop(self.database.remove(path.as_str())),
            }
        }
        self.evaluate(view, search);
    }

    /// The value of a row, with what the app knows about its file.
    pub fn value(&self, path: &str, property: &ResolvedProperty) -> Option<Value> {
        let row = self.database.row(self.database.id(path)?)?;
        let value = row.properties.get(property.key());
        let value = system_value(&property.kind(), value, &NoteSource::default());
        value.map(std::borrow::Cow::into_owned)
    }
}

/// The view with this id, or the one that the database opens with.
fn evaluate(database: &Database, view: Option<&str>, search: &str) -> Option<Evaluation> {
    let config = database.config();
    let view = view.and_then(|id| config.view(id));
    let view = view.or_else(|| config.opening_view())?;
    database.evaluate(&view.id, search)
}

fn row(file: NoteFile<'_>) -> Row {
    let since = |time: SystemTime| match time.duration_since(UNIX_EPOCH) {
        Ok(after) => i64::try_from(after.as_millis()).unwrap_or(i64::MAX),
        Err(before) => i64::try_from(before.duration().as_millis()).map_or(i64::MIN, |it| -it),
    };
    Row::new(
        file.path.as_str().into(),
        file.note.properties().clone(),
        file.note.excerpt().to_owned(),
        since(file.modified),
        file.size,
    )
}

fn rows_of<'a>(
    notes: &'a Snapshot,
    folder: &'a VaultPath,
    settings: &'a VaultPath,
) -> impl Iterator<Item = NoteFile<'a>> + use<'a> {
    let files = notes.notes_in(folder);
    files.filter(move |file| {
        file.path != settings && is_row_path(file.path.as_str(), folder.as_str())
    })
}

/// Compares two lists of notes by path, and brings `seen` up to date.
fn follow<'a>(
    seen: &mut Vec<(VaultPath, Arc<Note>)>,
    now: impl Iterator<Item = NoteFile<'a>>,
) -> Vec<RowChange> {
    let mut changes = Vec::new();
    let mut before = std::mem::take(seen).into_iter().peekable();
    for file in now {
        while let Some((gone, _)) = before.next_if(|(path, _)| path < file.path) {
            changes.push(RowChange::Remove(gone));
        }
        let known = before.next_if(|(path, _)| path == file.path);
        let is_same = known.is_some_and(|(_, note)| Arc::ptr_eq(&note, file.note));
        seen.push((file.path.clone(), file.note.clone()));
        if !is_same {
            changes.push(RowChange::Put(row(file)));
        }
    }
    changes.extend(before.map(|(gone, _)| RowChange::Remove(gone)));
    changes
}

fn settings_of(note: &Note) -> Option<DatabaseNote> {
    let value = note.properties().get(DATABASE_KEY)?;
    Some(DatabaseNote::from_value(value))
}

/// Keeps the place of a row that this app renames in the manual orders of its database, which may
/// not be open.
pub(crate) fn follow_renames(cx: &mut App) {
    cx.observe_new::<OpenVault>(|_, _, cx| {
        cx.subscribe_self(|_, event, cx| {
            if let OpenVaultEvent::Renamed { from, to } = event {
                keep_place(&cx.entity(), from, to, cx);
            }
        })
        .detach();
    })
    .detach();
}

fn keep_place(vault: &Entity<OpenVault>, from: &VaultPath, to: &VaultPath, cx: &App) {
    let Some(folder) = from.parent().filter(|folder| !folder.is_root()) else {
        return;
    };
    let is_row = |path: &VaultPath| is_row_path(path.as_str(), folder.as_str());
    let Ok(note) = VaultPath::parse(&database_note_path(folder.as_str())) else {
        return;
    };
    let index = LiveIndex::existing(vault, cx).and_then(|index| index.read(cx).snapshot());
    let settings = index.and_then(|index| index.note(&note));
    if !is_row(from) || !is_row(to) || !settings.is_some_and(|note| is_database(note)) {
        return;
    }
    let title = |path: &VaultPath| row_title(path.as_str()).to_owned();
    let (from, to) = (title(from), title(to));
    let rename = move |config: &mut DatabaseConfig| {
        config.rename_row(&from, &to);
    };
    let kept = edit_settings(vault, &note, rename, cx);
    cx.spawn(async move |_| {
        if let Err(error) = kept.await {
            log::warn!("the place of a renamed row was not kept: {error}");
        }
    })
    .detach();
}

fn edit_settings(
    vault: &Entity<OpenVault>,
    note: &VaultPath,
    edit: impl Fn(&mut DatabaseConfig) + Send + Sync + 'static,
    cx: &App,
) -> Task<Result<(), EditError<SettingsError>>> {
    let plan = move |source: &str| -> Result<(Patch, ()), SettingsError> {
        let mut note = DatabaseNote::read(source).ok_or(SettingsError::NotADatabase)?;
        let before = note.config.clone();
        edit(&mut note.config);
        let has_changed = note.config != before;
        let changes: Vec<_> = has_changed
            .then(|| note.change())
            .transpose()?
            .into_iter()
            .collect();
        Ok((patch_frontmatter(source, &changes)?, ()))
    };
    let (vault, note) = (vault.clone(), note.clone());
    cx.spawn(async move |cx| edit_note(&vault, &note, plan, cx).await)
}

/// Whether the index knows this note as a database.
pub(crate) fn is_database(note: &Note) -> bool {
    note.properties().contains_key(DATABASE_KEY)
}

/// The text of a new row.
pub(crate) fn new_note(
    properties: &PropertyMap,
    body: &str,
    schema: &VaultSchema,
) -> Result<String, NewRowError> {
    let set = |(key, value): (&str, &Value)| PropertyChange::Set {
        key: key.to_owned(),
        value: value.clone(),
    };
    let now = Zoned::now().timestamp().into();
    let mut changes = system_changes(NoteEvent::Created, schema, properties, &now, None);
    changes.extend(properties.iter().map(set));
    let mut text = patch_frontmatter("", &changes)?.apply("");
    if !body.is_empty() {
        if !text.is_empty() {
            text.push('\n');
        }
        text.push_str(body);
        text.push('\n');
    }
    Ok(text)
}

impl OpenDatabase {
    /// `note` is the folder note, which has the settings.
    pub fn new(
        vault: &Entity<OpenVault>,
        note: VaultPath,
        view: Option<String>,
        cx: &mut Context<Self>,
    ) -> Self {
        let context = ValueContext::of(vault, cx);
        let folder = note.parent().unwrap_or_else(VaultPath::root);
        let subscriptions = [
            cx.observe(&context.index, |this, _, cx| this.follow(cx)),
            cx.observe(&context.properties, |this, _, cx| {
                this.follow_environment(cx);
            }),
        ];
        let mut this = Self {
            vault: vault.clone(),
            folder,
            note,
            context,
            state: State::Loading {
                _read: Task::ready(()),
                is_old: false,
            },
            view,
            search: String::new(),
            settings: None,
            seen: Vec::new(),
            _subscriptions: subscriptions,
        };
        this.follow(cx);
        this
    }

    pub fn vault(&self) -> &Entity<OpenVault> {
        &self.vault
    }

    pub fn folder(&self) -> &VaultPath {
        &self.folder
    }

    pub fn note(&self) -> &VaultPath {
        &self.note
    }

    pub fn context(&self) -> &ValueContext {
        &self.context
    }

    pub fn may_change(&self, row: &VaultPath, cx: &App) -> bool {
        self.vault.read(cx).vault().may_write(row)
    }

    /// Nothing while the rows are read, or when the folder is no database.
    pub fn ready(&self) -> Option<&Ready> {
        match &self.state {
            State::Ready(ready) => Some(ready),
            State::Loading { .. } | State::NotADatabase => None,
        }
    }

    pub fn is_loading(&self) -> bool {
        matches!(self.state, State::Loading { .. })
    }

    pub fn search(&self) -> &str {
        &self.search
    }

    pub fn set_search(&mut self, search: &str, cx: &mut Context<Self>) {
        if self.search != search {
            search.clone_into(&mut self.search);
            self.evaluate(cx);
        }
    }

    pub fn set_view(&mut self, view: &str, cx: &mut Context<Self>) {
        if self.view.as_deref() != Some(view) {
            self.view = Some(view.to_owned());
            self.evaluate(cx);
        }
    }

    pub fn view_id(&self) -> Option<&str> {
        self.view.as_deref()
    }

    fn evaluate(&mut self, cx: &mut Context<Self>) {
        if let State::Ready(ready) = &mut self.state {
            ready.evaluate(self.view.as_deref(), &self.search);
        }
        cx.notify();
    }

    fn environment(&self, cx: &App) -> Option<Environment> {
        let properties = self.context.properties.read(cx);
        Some(Environment {
            schema: properties.schema().clone(),
            types: properties.types().clone(),
            collation: properties.collation()?.clone(),
            current_user: properties.authors().current(),
            today: today()?,
            time_zone: TimeZone::system(),
        })
    }

    fn follow_environment(&mut self, cx: &mut Context<Self>) {
        if let State::Loading { is_old, .. } = &mut self.state {
            *is_old = true;
            return;
        }
        let environment = self.environment(cx);
        if let (State::Ready(ready), Some(environment)) = (&mut self.state, environment) {
            ready.database.set_environment(environment);
            ready.evaluate(self.view.as_deref(), &self.search);
        }
        cx.notify();
    }

    /// Reads the values that depend on the day again when a new one began.
    pub fn follow_day(&mut self, cx: &mut Context<Self>) {
        let is_over = self.ready().is_some_and(|ready| {
            let day = ready.database.environment().today;
            today().is_some_and(|today| today != day)
        });
        if is_over {
            self.follow_environment(cx);
        }
    }

    fn follow(&mut self, cx: &mut Context<Self>) {
        let Some(notes) = self.context.index.read(cx).snapshot().cloned() else {
            return;
        };
        let settings = notes.note(&self.note).cloned();
        let Some(settings) = settings.filter(|settings| is_database(settings)) else {
            if notes.waiting() == 0 {
                self.state = State::NotADatabase;
                self.settings = None;
                self.seen.clear();
                cx.notify();
            }
            return;
        };
        let is_same = self.settings.as_ref();
        let is_same = is_same.is_some_and(|known| Arc::ptr_eq(known, &settings));
        let State::Ready(ready) = &mut self.state else {
            if self.settings.is_none() {
                self.load(notes, settings, cx);
            }
            return;
        };
        let changes = follow(&mut self.seen, rows_of(&notes, &self.folder, &self.note));
        if is_same && changes.is_empty() {
            return;
        }
        let (view, search) = (self.view.as_deref(), &self.search);
        if !is_same && let Some(note) = settings_of(&settings) {
            ready.database.set_config(note.config);
            ready.error = note.error;
            ready.evaluate(view, search);
        }
        ready.apply_all(changes, view, search);
        self.settings = Some(settings);
        cx.notify();
    }

    /// Reads and sorts all rows in the background.
    fn load(&mut self, notes: Snapshot, settings: Arc<Note>, cx: &mut Context<Self>) {
        let (Some(note), Some(environment)) = (settings_of(&settings), self.environment(cx)) else {
            return;
        };
        self.settings = Some(settings);
        let (folder, path) = (self.folder.clone(), self.note.clone());
        let (view, search) = (self.view.clone(), self.search.clone());
        let read = cx.background_spawn(async move {
            let files = rows_of(&notes, &folder, &path);
            let (seen, rows) = files
                .map(|file| ((file.path.clone(), file.note.clone()), row(file)))
                .unzip();
            let ready = Ready::new(note, rows, environment, view.as_deref(), &search);
            (seen, ready)
        });
        let read = cx.spawn(async move |this, cx| {
            let (seen, ready) = read.await;
            this.update(cx, |this, cx| {
                if let Some(ready) = ready {
                    let is_old = matches!(this.state, State::Loading { is_old: true, .. });
                    this.view.get_or_insert_with(|| ready.view().id.clone());
                    this.seen = seen;
                    this.state = State::Ready(Box::new(ready));
                    if is_old {
                        this.follow_environment(cx);
                    }
                    this.follow(cx);
                    cx.notify();
                }
            })
            .ok();
        });
        self.state = State::Loading {
            _read: read,
            is_old: false,
        };
        cx.notify();
    }

    /// Changes the settings in the folder note.
    pub fn change_settings(
        &self,
        edit: impl Fn(&mut DatabaseConfig) + Send + Sync + 'static,
        cx: &App,
    ) -> Task<Result<(), EditError<SettingsError>>> {
        edit_settings(&self.vault, &self.note, edit, cx)
    }

    /// Changes the view that shows.
    pub fn change_view(
        &self,
        edit: impl Fn(&mut View) + Send + Sync + 'static,
        cx: &App,
    ) -> Task<Result<(), EditError<SettingsError>>> {
        let id = self.ready().map(|ready| ready.view().id.clone());
        let edit = move |config: &mut DatabaseConfig| {
            if let Some(view) = id.as_deref().and_then(|id| config.view_mut(id)) {
                edit(view);
            }
        };
        self.change_settings(edit, cx)
    }

    /// Makes a view the one that the database opens with.
    pub fn set_default_view(
        &self,
        view: String,
        cx: &App,
    ) -> Task<Result<(), EditError<SettingsError>>> {
        let edit = move |config: &mut DatabaseConfig| {
            if config.view(&view).is_some() {
                config.default_view = Some(view.clone());
            }
        };
        self.change_settings(edit, cx)
    }

    /// Takes a view out of the settings. When it shows, the one that the database opens with comes
    /// in its place.
    pub fn delete_view(
        &mut self,
        view: String,
        cx: &mut Context<Self>,
    ) -> Task<Result<(), EditError<SettingsError>>> {
        if let Some(ready) = self.ready()
            && ready.view().id == view
        {
            let mut left = ready.database.config().clone();
            left.remove_view(&view);
            if let Some(next) = left.opening_view().map(|next| next.id.clone()) {
                self.set_view(&next, cx);
            }
        }
        self.change_settings(move |config| config.remove_view(&view), cx)
    }

    pub fn change_value(
        &self,
        row: VaultPath,
        property: ResolvedProperty,
        edit: ValueEdit,
        cx: &mut App,
    ) -> Task<Result<(), PropertyEditError>> {
        edit_property(&self.vault, row, property, edit, cx)
    }

    /// Makes a note that shows in the view: it gets what the filters and the group ask for.
    pub fn add_row(&self, new: NewRow, cx: &mut App) -> Task<Result<VaultPath, NewRowError>> {
        match self.new_row(&new) {
            Ok((text, path)) => {
                let created = self.vault.update(cx, |vault, cx| {
                    vault.create_file(path, text.into_bytes(), cx)
                });
                cx.background_spawn(async move { Ok(created.await?) })
            }
            Err(error) => Task::ready(Err(error)),
        }
    }

    fn new_row(&self, new: &NewRow) -> Result<(String, VaultPath), NewRowError> {
        let Ready { database, .. } = self.ready().ok_or(NewRowError::NotReady)?;
        let mut templates = database.config().templates.iter();
        let template = new.template.as_ref();
        let template = template.and_then(|id| templates.find(|template| template.id == *id));
        let view = self.ready().map(Ready::view).ok_or(NewRowError::NotReady)?;
        let mut properties = database.new_row_properties(view, new.group.as_ref(), template);
        for (key, value) in new.properties.iter() {
            properties.set(key, value.clone());
        }
        let body = template.map_or("", |template| &template.body);
        let text = new_note(&properties, body, &database.environment().schema)?;
        Ok((text, self.folder.join(&FileName::parse(NEW_ROW)?)))
    }

    /// Puts a row before another one in the manual order of the view.
    pub fn move_row(
        &self,
        dragged: &VaultPath,
        target: &VaultPath,
        cx: &App,
    ) -> Task<Result<(), EditError<SettingsError>>> {
        let order = self.ready().and_then(|ready| {
            let rows = ready.evaluation.rows().iter();
            let rows: Vec<_> = rows.filter_map(|id| ready.database.row(*id)).collect();
            reorder_titles(&rows, dragged.as_str(), target.as_str())
        });
        match order {
            Some(order) => self.change_view(move |view| view.order.clone_from(&order), cx),
            None => Task::ready(Ok(())),
        }
    }

    /// Where the note of a row goes when it gets another name.
    pub fn renamed_row(&self, name: &str) -> Result<VaultPath, NameError> {
        Ok(self
            .folder
            .join(&FileName::parse(&format!("{}.md", name.trim()))?))
    }
}
