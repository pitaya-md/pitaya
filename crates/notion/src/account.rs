//! What came from a Notion account over its API, as the import sees it: where every page, file and
//! database goes, and what the databases need.

mod page;
mod text;
mod values;
mod views;
mod write;

use std::collections::{BTreeMap, HashMap, HashSet};

use import::{LeftOut, LeftOutReason, Names, Table as NewTable, file_name, portable};
use jiff::tz::TimeZone;
use language::tr;
use notes_index::in_parallel;
use notion_client::{
    Block, DatabaseRecord, Download, FileState, Id, PageRecord, Problem, StoredFile, Summary,
};
use properties::Label;
use serde_json::{Value, json};
use vault::VaultPath;

pub use self::write::import_account;
use self::{
    text::plain,
    values::{options, sight},
};
use crate::{
    Finding,
    column::{Column, Kind, Seen, Sight, words},
    database::Database,
    import::tables,
};

/// A path has to fit into what every system takes, together with the folder of the vault. Pages that
/// are in each other even deeper go next to each other.
const LONGEST_FOLDER: usize = 500;

/// A download from a Notion account, read but not yet imported.
pub struct Account {
    download: Download,
    /// Why some pages are still in Notion.
    stopped: Option<notion_client::Error>,
    /// Names by the ids of people.
    people: BTreeMap<Id, String>,
    time_zone: TimeZone,
    pages: Vec<Page>,
    page_at: HashMap<Id, usize>,
    files: Vec<File>,
    /// By the object that has it and its place there.
    file_at: HashMap<(Id, String), usize>,
    /// How many files have a name, by the page and the name.
    names: HashMap<String, usize>,
    /// What Notion calls data sources, in the order of `databases`.
    tables: Vec<Table>,
    databases: Vec<Database>,
    /// The tables that a database shows, by its id.
    shown: HashMap<Id, Vec<usize>>,
    /// Every folder that the import makes.
    folders: Vec<VaultPath>,
    left_out: Vec<LeftOut>,
    findings: import::Findings<Finding>,
}

struct Page {
    id: Id,
    title: String,
    path: VaultPath,
    table: Option<usize>,
}

struct File {
    stored: StoredFile,
    path: VaultPath,
    /// That of the page or the database that has it, and its name there, as in an export.
    key: String,
}

struct Table {
    /// The data source, or nothing for rows whose database is not here.
    source: Value,
    /// The database itself, for its icon, cover and description.
    database: Value,
    /// The name of the property with the names of its rows.
    title: String,
    /// In the order of the columns of its [`Database`].
    fields: Vec<Field>,
    has_buttons: bool,
    views: Vec<TableView>,
}

/// What Notion says about a property.
struct Field {
    id: String,
    schema: Value,
}

struct TableView {
    view: Value,
    /// The page that shows it, when it is not the one of the database.
    shown_in: Option<String>,
}

/// What a page says about everything but its text.
struct Facts {
    title: String,
    /// The data source of a row.
    source: Option<Id>,
    parent: Option<Id>,
    /// The pages and databases that are in its text.
    inside: Vec<Id>,
    files: Vec<StoredFile>,
    people: Vec<(Id, String)>,
    /// What the values say about their properties, by the ids of these.
    seen: Vec<(String, Sight)>,
    /// The properties of a row, without their values.
    properties: Vec<(String, Value)>,
}

impl Account {
    /// `summary` and `stopped` are what [`Download::run`] answered. `time_zone` is that of the person, in which days begin.
    pub fn read(
        download: Download,
        summary: &Summary,
        stopped: Option<notion_client::Error>,
        time_zone: TimeZone,
    ) -> Result<Self, notion_client::Error> {
        let read = |id: &Id| -> notion_client::Result<Option<(Id, Facts)>> {
            let record = download.page(id)?;
            Ok(record.map(|record| (id.clone(), Facts::read(&record, &time_zone))))
        };
        let mut pages = Vec::new();
        for page in in_parallel(&summary.pages, read) {
            pages.extend(page?);
        }
        let mut databases = Vec::new();
        for id in &summary.databases {
            databases.extend(download.database(id)?.map(|record| (id.clone(), record)));
        }
        let mut account = Self {
            people: download.people()?,
            download,
            stopped,
            time_zone,
            page_at: HashMap::new(),
            pages: Vec::new(),
            files: Vec::new(),
            file_at: HashMap::new(),
            names: HashMap::new(),
            tables: Vec::new(),
            databases: Vec::new(),
            shown: HashMap::new(),
            folders: Vec::new(),
            left_out: Vec::new(),
            findings: import::Findings::default(),
        };
        account.place(&pages, databases);
        for problem in &summary.problems {
            account.tell(problem);
        }
        Ok(account)
    }

    pub fn note_count(&self) -> usize {
        self.pages.len()
    }

    pub fn attachment_count(&self) -> usize {
        self.files.len()
    }

    /// The properties that the vault needs, for [`import::fit`]. [`import_account`] takes the answer.
    pub fn tables(&self) -> Vec<NewTable> {
        tables(&self.databases)
    }

    fn tell(&mut self, problem: &Problem) {
        let page = self.page_at.get(&problem.id);
        let path = page.map_or_else(
            || address_of(&problem.id),
            |page| self.pages[*page].title.clone(),
        );
        self.left_out.push(LeftOut {
            path,
            reason: LeftOutReason::Unreadable(problem.reason.clone()),
        });
    }

    fn place(&mut self, pages: &[(Id, Facts)], databases: Vec<(Id, DatabaseRecord)>) {
        let mut inside = HashMap::new();
        for (id, facts) in pages {
            self.people.extend(facts.people.iter().cloned());
            for child in facts.inside.iter().filter(|child| *child != id) {
                inside.entry(child.clone()).or_insert_with(|| id.clone());
            }
        }
        let mut plan = Plan::new(pages, &inside);
        let database_files = self.add_tables(pages, databases, &mut plan);
        let mut places = Places {
            plan: &plan,
            names: Names::default(),
            pages: HashMap::new(),
            tables: HashMap::new(),
            on_the_way: HashSet::new(),
            folders: HashSet::new(),
        };
        for index in 0..self.tables.len() {
            if plan.tables[index].is_database {
                let note = places.table(index).map(|(_, note)| note);
                self.databases[index].note = note;
            }
        }
        for (id, facts) in pages {
            let Some(path) = places.page(id) else {
                self.left_out.push(LeftOut {
                    path: facts.title.clone(),
                    reason: LeftOutReason::UnsupportedName,
                });
                continue;
            };
            self.page_at.insert(id.clone(), self.pages.len());
            let source = facts.source.as_ref();
            self.pages.push(Page {
                id: id.clone(),
                title: facts.title.clone(),
                path,
                table: source.and_then(|source| plan.table_of.get(source).copied()),
            });
        }
        for (table, files) in database_files {
            for file in files {
                let database = self.databases[table].key.clone();
                self.add_file(file, &plan.tables[table].name, &database, |file| {
                    let (folder, _) = places.table(table)?;
                    places.file(&folder, file)
                });
            }
        }
        for (id, facts) in pages {
            if !self.page_at.contains_key(id) {
                continue;
            }
            for file in &facts.files {
                self.add_file(file.clone(), &facts.title, id.as_str(), |file| {
                    let folder = places.inside(id)?;
                    places.file(&folder, file)
                });
            }
        }
        for (index, database) in self.databases.iter_mut().enumerate() {
            let rows = plan.tables[index].rows.iter();
            let rows = rows.filter_map(|row| Some(&self.pages[*self.page_at.get(row)?]));
            let names =
                rows.filter_map(|row| Some(row.path.name().strip_suffix(".md")?.to_owned()));
            database.order = names.collect();
        }
        let folders = places.folders.into_iter();
        self.folders = folders.filter(|folder| !folder.is_root()).collect();
        self.folders.sort();
    }

    fn add_file(
        &mut self,
        stored: StoredFile,
        owner: &str,
        owner_key: &str,
        place: impl FnOnce(&str) -> Option<VaultPath>,
    ) {
        // No note of this app can show it.
        if stored.place == "icon" {
            return;
        }
        let key = (stored.of.clone(), stored.place.clone());
        if self.file_at.contains_key(&key) {
            return;
        }
        let reason = match &stored.state {
            FileState::Here(_) => match place(&stored.name) {
                Some(path) => {
                    self.file_at.insert(key, self.files.len());
                    let key = self.key_of(owner_key, &stored.name);
                    self.files.push(File { stored, path, key });
                    return;
                }
                None => LeftOutReason::UnsupportedName,
            },
            FileState::TooLarge => unreadable(tr!("it is larger than 1 GB")),
            FileState::NoRoom => unreadable(tr!("the files before it took all the room of an \
                                                 import")),
            FileState::Failed(reason) => unreadable(reason),
        };
        self.left_out.push(LeftOut {
            path: tr!("{name} in {place}", name = stored.name, place = owner),
            reason,
        });
    }

    /// Notion gives the second file with the same name in a page a number.
    fn key_of(&mut self, owner: &str, name: &str) -> String {
        let key = format!("{owner}/{name}");
        let count = self.names.entry(key.clone()).or_default();
        *count += 1;
        match (*count, name.rsplit_once('.')) {
            (1, _) => key,
            (count, Some((stem, ending))) => format!("{owner}/{stem} {}.{ending}", count - 1),
            (count, None) => format!("{key} {}", count - 1),
        }
    }

    /// Adds the databases with their properties, and answers the files of each.
    fn add_tables(
        &mut self,
        pages: &[(Id, Facts)],
        databases: Vec<(Id, DatabaseRecord)>,
        plan: &mut Plan<'_>,
    ) -> Vec<(usize, Vec<StoredFile>)> {
        let mut files = Vec::new();
        // The database that a table is in comes first, before those that only show it.
        let is_own = |id: &Id, source: &Value| {
            source["parent"]["database_id"]
                .as_str()
                .and_then(Id::parse)
                .as_ref()
                == Some(id)
        };
        for only_own in [true, false] {
            for (id, record) in &databases {
                let is_alone = record.sources.len() == 1;
                for source in &record.sources {
                    let source_id = id_of(&source.source);
                    let Some(source_id) =
                        source_id.filter(|source| !plan.table_of.contains_key(source))
                    else {
                        continue;
                    };
                    if only_own && !is_own(id, &source.source) {
                        continue;
                    }
                    plan.table_of.insert(source_id, self.tables.len());
                    plan.tables.push(PlannedTable {
                        name: name_of(&record.database, &source.source, is_alone),
                        parent: parent_of(&record.database).filter(|parent| plan.knows(parent)),
                        database: Some(id.clone()),
                        rows: source.rows.clone(),
                        is_database: true,
                    });
                    if !files.iter().any(|(_, of, _)| of == id) {
                        files.push((self.tables.len(), id.clone(), record.files.clone()));
                    }
                    self.tables.push(Table {
                        source: source.source.clone(),
                        database: record.database.clone(),
                        title: String::new(),
                        fields: Vec::new(),
                        has_buttons: false,
                        views: Vec::new(),
                    });
                }
            }
        }
        // Rows that were chosen without their database still have their properties.
        for (id, facts) in pages {
            let Some(source) = &facts.source else {
                continue;
            };
            if let Some(known) = plan.table_of.get(source) {
                let table = &mut plan.tables[*known];
                if !table.is_database {
                    table.rows.push(id.clone());
                    for (property, schema) in &facts.properties {
                        self.tables[*known].source["properties"][property] = schema.clone();
                    }
                }
                continue;
            }
            plan.table_of.insert(source.clone(), self.tables.len());
            plan.tables.push(PlannedTable {
                name: String::new(),
                parent: None,
                database: None,
                rows: vec![id.clone()],
                is_database: false,
            });
            let properties = facts.properties.iter().cloned();
            let properties: serde_json::Map<_, _> = properties.collect();
            self.tables.push(Table {
                source: json!({ "properties": properties }),
                database: Value::Null,
                title: String::new(),
                fields: Vec::new(),
                has_buttons: false,
                views: Vec::new(),
            });
        }
        for (id, record) in databases {
            self.add_views(&id, record, plan);
        }
        self.add_columns(pages, plan);
        files
            .into_iter()
            .map(|(table, _, files)| (table, files))
            .collect()
    }

    fn add_views(&mut self, id: &Id, record: DatabaseRecord, plan: &Plan<'_>) {
        let table_of = |source: Option<Id>| source.and_then(|id| plan.table_of.get(&id).copied());
        let sources = record.sources.iter();
        let mut shown: Vec<_> = sources
            .filter_map(|source| table_of(id_of(&source.source)))
            .collect();
        for view in record.views {
            let table = table_of(view["data_source_id"].as_str().and_then(Id::parse));
            shown.extend(table.filter(|table| !shown.contains(table)));
            // A dashboard is of no table alone.
            let Some(table) = table.or_else(|| shown.first().copied()) else {
                continue;
            };
            let is_own = plan.tables[table].database.as_ref() == Some(id);
            let page = || {
                let page = plan.inside.get(id).and_then(|page| plan.titles.get(page));
                page.map_or_else(|| "linked".to_owned(), |title| words(title))
            };
            self.tables[table].views.push(TableView {
                view,
                shown_in: (!is_own).then(page),
            });
        }
        self.shown.insert(id.clone(), shown);
    }

    fn add_columns(&mut self, pages: &[(Id, Facts)], plan: &Plan<'_>) {
        let mut seen: HashMap<(usize, String), Vec<Seen>> = HashMap::new();
        for (_, facts) in pages {
            let table = facts.source.as_ref();
            let Some(table) = table.and_then(|source| plan.table_of.get(source)) else {
                continue;
            };
            for (id, sight) in &facts.seen {
                seen.entry((*table, id.clone())).or_default().push(Seen {
                    name: String::new(),
                    kind: Kind::Unknown,
                    sight: sight.clone(),
                });
            }
        }
        for (index, table) in self.tables.iter_mut().enumerate() {
            let properties = table.source["properties"].take();
            let mut columns = Vec::new();
            for (name, schema) in properties.as_object().into_iter().flatten() {
                let kind = schema["type"].as_str().unwrap_or_default();
                let name = words(name);
                match kind {
                    "title" => {
                        table.title = name;
                        continue;
                    }
                    "button" => {
                        table.has_buttons = true;
                        continue;
                    }
                    _ if Label::parse(&name).is_err() => {
                        let database = &plan.tables[index].name;
                        self.left_out.push(LeftOut {
                            path: tr!("The property “{name}” of {database}"),
                            reason: LeftOutReason::UnsupportedName,
                        });
                        continue;
                    }
                    _ => {}
                }
                let kind = Kind::read(kind);
                let id = schema["id"].as_str().unwrap_or_default().to_owned();
                let mut all = vec![Seen {
                    name,
                    kind,
                    sight: options(schema, kind),
                }];
                let values = seen.remove(&(index, id.clone())).unwrap_or_default();
                all.extend(values.into_iter().map(|seen| Seen { kind, ..seen }));
                let target = schema["relation"]["data_source_id"].as_str();
                let target = target.and_then(Id::parse);
                let target = target.and_then(|target| plan.table_of.get(&target).copied());
                let all: Vec<_> = all.iter().collect();
                if let Some(column) = Column::plan(&all, target.into_iter().collect()) {
                    columns.push(column);
                    table.fields.push(Field {
                        id,
                        schema: schema.clone(),
                    });
                }
            }
            let planned = &plan.tables[index];
            self.databases.push(Database {
                name: planned.name.clone(),
                note: None,
                key: table_key(planned, &self.databases),
                has_page: false,
                row_count: planned.rows.len(),
                shown: Vec::new(),
                order: Vec::new(),
                columns,
            });
        }
    }
}

impl Facts {
    fn read(record: &PageRecord, time_zone: &TimeZone) -> Self {
        let page = &record.page;
        let content = record.content.as_ref();
        let blocks = content.map_or(&[][..], |content| &content.blocks);
        let properties = page["properties"].as_object();
        let properties = || properties.into_iter().flatten();
        let title = properties().find(|(_, value)| value["type"] == "title");
        let source = page["parent"]["data_source_id"].as_str();
        let mut facts = Self {
            title: title.map_or(String::new(), |(_, title)| words(&plain(&title["title"]))),
            source: source.and_then(Id::parse),
            parent: parent_of(page),
            inside: Vec::new(),
            files: content.map_or(Vec::new(), |content| content.files.clone()),
            people: Vec::new(),
            seen: Vec::new(),
            properties: Vec::new(),
        };
        if facts.source.is_some() {
            for (name, value) in properties() {
                let (id, kind) = (&value["id"], &value["type"]);
                let schema = json!({ "id": id, "type": kind });
                facts.properties.push((name.clone(), schema));
                let id = id.as_str().unwrap_or_default();
                let sight = sight(value, time_zone);
                facts.seen.extend(sight.map(|sight| (id.to_owned(), sight)));
                for person in value["people"].as_array().into_iter().flatten() {
                    facts.meet(person);
                }
                facts.meet(&value["created_by"]);
                facts.meet(&value["last_edited_by"]);
            }
        }
        facts.look_into(blocks);
        facts
    }

    fn meet(&mut self, person: &Value) {
        let name = person["name"].as_str().map(str::to_owned);
        self.people.extend(id_of(person).zip(name));
    }

    fn look_into(&mut self, blocks: &[Block]) {
        for block in blocks {
            let kind = block.block["type"].as_str();
            if matches!(kind, Some("child_page" | "child_database")) {
                self.inside.extend(id_of(&block.block));
            }
            self.look_into(&block.children);
        }
    }
}

/// What is where in Notion.
struct Plan<'a> {
    titles: HashMap<&'a Id, &'a str>,
    /// What a page says about its own place.
    parents: HashMap<&'a Id, (Option<&'a Id>, Option<&'a Id>)>,
    /// The page whose text has a page or a database.
    inside: &'a HashMap<Id, Id>,
    table_of: HashMap<Id, usize>,
    tables: Vec<PlannedTable>,
}

struct PlannedTable {
    name: String,
    parent: Option<Id>,
    database: Option<Id>,
    /// The oldest first.
    rows: Vec<Id>,
    /// Whether the database itself is here, and not only some of its rows.
    is_database: bool,
}

impl<'a> Plan<'a> {
    fn new(pages: &'a [(Id, Facts)], inside: &'a HashMap<Id, Id>) -> Self {
        let parents = pages.iter().map(|(id, facts)| {
            let parents = (facts.source.as_ref(), facts.parent.as_ref());
            (id, parents)
        });
        Self {
            titles: pages
                .iter()
                .map(|(id, facts)| (id, &*facts.title))
                .collect(),
            parents: parents.collect(),
            inside,
            table_of: HashMap::new(),
            tables: Vec::new(),
        }
    }

    fn knows(&self, page: &Id) -> bool {
        self.titles.contains_key(page)
    }
}

/// Gives names, and the folders of Notion their place.
struct Places<'a> {
    plan: &'a Plan<'a>,
    names: Names,
    pages: HashMap<Id, VaultPath>,
    /// The folder and the note of a database.
    tables: HashMap<usize, (VaultPath, VaultPath)>,
    /// Pages whose place depends on that of the one that is asked for.
    on_the_way: HashSet<Id>,
    folders: HashSet<VaultPath>,
}

impl Places<'_> {
    fn page(&mut self, id: &Id) -> Option<VaultPath> {
        if let Some(path) = self.pages.get(id) {
            return Some(path.clone());
        }
        let plan = self.plan;
        let title = plan.titles.get(id)?;
        let folder = match self.on_the_way.insert(id.clone()) {
            true => self.folder_of(id),
            // A copy of a block can be inside of the page that it has.
            false => Some(VaultPath::root()),
        };
        self.on_the_way.remove(id);
        if let Some(path) = self.pages.get(id) {
            return Some(path.clone());
        }
        // The name is also that of the folder for what is below the page.
        let path = self.names.take(&folder?, &portable(title), &[".md", ""])?;
        self.pages.insert(id.clone(), path.clone());
        Some(path)
    }

    /// The folder that has the note of a page.
    fn folder_of(&mut self, id: &Id) -> Option<VaultPath> {
        let plan = self.plan;
        let (source, parent) = plan.parents.get(id).copied().unwrap_or_default();
        let table = source.and_then(|source| plan.table_of.get(source));
        if let Some(table) = table.filter(|table| plan.tables[**table].is_database) {
            return self.table(*table).map(|(folder, _)| folder);
        }
        let parent = parent.filter(|parent| plan.knows(parent));
        match parent.or_else(|| plan.inside.get(id)) {
            Some(parent) => self.inside(parent),
            None => Some(VaultPath::root()),
        }
    }

    /// The folder for what is below a page.
    fn inside(&mut self, page: &Id) -> Option<VaultPath> {
        let note = self.page(page)?;
        let folder = VaultPath::parse(note.as_str().strip_suffix(".md")?).ok()?;
        let folder = match folder.as_str().len() > LONGEST_FOLDER {
            true => note.parent()?,
            false => folder,
        };
        self.folders.insert(folder.clone());
        Some(folder)
    }

    fn table(&mut self, index: usize) -> Option<(VaultPath, VaultPath)> {
        if let Some(places) = self.tables.get(&index) {
            return Some(places.clone());
        }
        let plan = self.plan;
        let table = &plan.tables[index];
        let inside = table.database.as_ref().and_then(|id| plan.inside.get(id));
        let parent = match table.parent.as_ref().or(inside) {
            Some(parent) => self.inside(parent)?,
            None => VaultPath::root(),
        };
        if let Some(places) = self.tables.get(&index) {
            return Some(places.clone());
        }
        let folder = self
            .names
            .take(&parent, &portable(&table.name), &["", ".md"])?;
        let note = self.names.take(&folder, folder.name(), &[".md"])?;
        self.folders.insert(folder.clone());
        self.tables.insert(index, (folder.clone(), note.clone()));
        Some((folder, note))
    }

    fn file(&mut self, folder: &VaultPath, name: &str) -> Option<VaultPath> {
        let (stem, ending) = file_name(name);
        self.names.take(folder, &stem, &[&ending])
    }
}

/// A database can have more than one table, and each becomes a database here.
fn name_of(database: &Value, source: &Value, is_alone: bool) -> String {
    let database = words(&plain(&database["title"]));
    let source = words(&plain(&source["title"]));
    match (&*database, &*source) {
        ("", source) => source.to_owned(),
        (database, "") => database.to_owned(),
        (database, _) if is_alone => database.to_owned(),
        (database, source) if database == source => source.to_owned(),
        (database, source) => format!("{database}: {source}"),
    }
}

/// The id of the database, as in an export. Another table of the same database gets a number.
fn table_key(table: &PlannedTable, before: &[Database]) -> String {
    let id = table.database.as_ref().map_or("", Id::as_str);
    let is_same = |other: &&Database| other.key.split('/').next() == Some(id);
    match before.iter().filter(is_same).count() {
        0 => id.to_owned(),
        count => format!("{id}/{count}"),
    }
}

fn parent_of(object: &Value) -> Option<Id> {
    Id::parse(object["parent"]["page_id"].as_str()?)
}

fn id_of(object: &Value) -> Option<Id> {
    Id::parse(object["id"].as_str()?)
}

/// Where a page is in Notion.
fn address_of(id: &Id) -> String {
    format!("https://app.notion.com/p/{id}")
}

fn unreadable(reason: impl ToString) -> LeftOutReason {
    LeftOutReason::Unreadable(reason.to_string())
}
