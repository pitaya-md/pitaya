//! Goes from the chosen pages to all that is inside of them.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    iter,
    sync::atomic::Ordering,
    thread,
};

use language::tr;
use parking_lot::{Condvar, Mutex};
use serde_json::{Map, Value, json};

use crate::{
    Block, Client, DatabaseRecord, Error, Id, PageContent, PageRecord, Problem, Progress, Result,
    Root, SourceRecord, StoredFile, client::unreadable, folder::Folder,
};

/// An answer takes longer than the time between two requests, so more than one is on its way.
const WORKERS: usize = 4;
/// Nobody puts blocks this deep into each other.
const DEEPEST: usize = 64;
/// A page brings at most this many values of a property.
const MOST_VALUES: usize = 25;

/// How many properties a request can name.
const MOST_PROPERTIES: usize = 100;

/// What a download brought.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    /// Every page that is here, also those from before it stopped.
    pub pages: Vec<Id>,
    pub databases: Vec<Id>,
    pub problems: Vec<Problem>,
}

impl Summary {
    /// Takes out the pages whose place is not known yet, because what they are in is still missing.
    fn leave_unplaced(&mut self, parents: &HashMap<Id, Id>) {
        let problems = self.problems.iter().map(|problem| &problem.id);
        let here: HashSet<Id> = (self.pages.iter().chain(&self.databases).chain(problems))
            .cloned()
            .collect();
        let is_placed = |id: &Id| {
            let mut above = iter::successors(parents.get(id), |parent| parents.get(*parent));
            above.all(|parent| here.contains(parent))
        };
        self.pages.retain(is_placed);
        self.databases.retain(is_placed);
    }
}

enum Job {
    Page {
        id: Id,
        /// Whether its properties are in the folder already, as they are now.
        is_known: bool,
    },
    Database(Id),
}

#[derive(Default)]
struct Queue {
    jobs: Vec<Job>,
    seen: HashSet<Id>,
    /// The page or the database that each one was found in.
    parents: HashMap<Id, Id>,
    working: usize,
    summary: Summary,
    failure: Option<Error>,
}

/// What comes with the blocks of a page.
struct Found {
    files: Vec<StoredFile>,
    has_all_blocks: bool,
}

pub(crate) struct Crawl<'a> {
    pub client: &'a Client,
    pub folder: &'a Folder,
    /// What the person does not want, also where another page has it.
    pub excluded: &'a BTreeSet<Id>,
    pub progress: &'a Progress,
    queue: Mutex<Queue>,
    changed: Condvar,
}

impl<'a> Crawl<'a> {
    pub(crate) fn new(
        client: &'a Client,
        folder: &'a Folder,
        excluded: &'a BTreeSet<Id>,
        progress: &'a Progress,
    ) -> Self {
        Self {
            client,
            folder,
            excluded,
            progress,
            queue: Mutex::default(),
            changed: Condvar::new(),
        }
    }

    /// Answers what is here, and why it stopped before the end.
    pub(crate) fn run(self, roots: &[Root]) -> (Summary, Option<Error>) {
        if let Err(error) = self.people() {
            return (Summary::default(), Some(error));
        }
        for root in roots {
            match root {
                Root::Page(id) => self.add_page(id.clone(), None),
                Root::Database(id) => self.add_database(id.clone(), None),
            }
        }
        thread::scope(|scope| {
            for _ in 0..WORKERS {
                scope.spawn(|| self.work());
            }
        });
        let Queue {
            mut summary,
            failure,
            parents,
            ..
        } = self.queue.into_inner();
        let stopped = failure.or_else(|| self.progress.check().err());
        if stopped.is_some() {
            summary.leave_unplaced(&parents);
        }
        summary.pages.sort();
        summary.databases.sort();
        summary
            .problems
            .sort_by(|left, right| left.id.cmp(&right.id));
        (summary, stopped)
    }

    /// The names of the people in the workspace, because pages can have only their ids. Some keys may
    /// not ask for them.
    fn people(&self) -> Result<()> {
        let mut people = BTreeMap::new();
        let listed = self.client.list("users", self.progress, |user| {
            people.extend(Id::of(&user).zip(user["name"].as_str().map(str::to_owned)));
            Ok(())
        });
        match listed {
            Ok(()) => self.folder.keep_people(&people),
            Err(error) if error.is_of_one() => {
                log::info!("the people of Notion are not listed: {error}");
                Ok(())
            }
            Err(error) => Err(error),
        }
    }

    fn work(&self) {
        while let Some(job) = self.next() {
            // What is here already needs no request, which would notice the stop.
            let go_on = self.progress.check();
            let (id, done) = match &job {
                Job::Page { id, is_known } => (id, go_on.and_then(|()| self.page(id, *is_known))),
                Job::Database(id) => (id, go_on.and_then(|()| self.database(id))),
            };
            let mut queue = self.queue.lock();
            queue.working -= 1;
            match done {
                Ok(true) => {
                    self.progress.pages.fetch_add(1, Ordering::Relaxed);
                    match job {
                        Job::Page { id, .. } => queue.summary.pages.push(id),
                        Job::Database(id) => queue.summary.databases.push(id),
                    }
                }
                Ok(false) => {
                    self.progress.known.fetch_sub(1, Ordering::Relaxed);
                }
                Err(error) if error.is_of_one() => {
                    self.progress.pages.fetch_add(1, Ordering::Relaxed);
                    queue.summary.problems.push(Problem {
                        id: id.clone(),
                        reason: error.to_string(),
                    });
                }
                Err(error) => {
                    queue.failure.get_or_insert(error);
                }
            }
            self.changed.notify_all();
        }
    }

    fn next(&self) -> Option<Job> {
        let mut queue = self.queue.lock();
        loop {
            if queue.failure.is_some() {
                return None;
            }
            if let Some(job) = queue.jobs.pop() {
                queue.working += 1;
                return Some(job);
            }
            if queue.working == 0 {
                return None;
            }
            self.changed.wait(&mut queue);
        }
    }

    /// Whether this is the first time that something leads to it.
    fn is_new(&self, id: &Id, parent: Option<&Id>) -> bool {
        let mut queue = self.queue.lock();
        let is_new = !self.excluded.contains(id) && queue.seen.insert(id.clone());
        if is_new {
            if let Some(parent) = parent {
                queue.parents.insert(id.clone(), parent.clone());
            }
            self.progress.known.fetch_add(1, Ordering::Relaxed);
        }
        is_new
    }

    fn add(&self, job: Job) {
        self.queue.lock().jobs.push(job);
        self.changed.notify_one();
    }

    fn add_page(&self, id: Id, parent: Option<&Id>) {
        if self.is_new(&id, parent) {
            self.add(Job::Page {
                id,
                is_known: false,
            });
        }
    }

    fn add_database(&self, id: Id, parent: Option<&Id>) {
        if self.is_new(&id, parent) {
            self.add(Job::Database(id));
        }
    }

    /// Keeps the page with the content that it had, if any.
    fn know_page(&self, id: &Id, page: Value) -> Result<PageRecord> {
        let content = self.folder.page(id)?.and_then(|before| before.content);
        Ok(PageRecord { page, content })
    }

    /// Brings a page. It is not brought when it is in the trash.
    fn page(&self, id: &Id, is_known: bool) -> Result<bool> {
        let known = match is_known {
            true => self.folder.page(id)?,
            false => None,
        };
        let mut record = match known {
            Some(record) => record,
            None => {
                let page = self.client.get(&format!("pages/{id}"), self.progress)?;
                self.know_page(id, page)?
            }
        };
        if record.page["in_trash"] == true {
            return Ok(false);
        }
        self.complete(id, &mut record.page)?;
        if !record.is_current() {
            let again = || self.client.get(&format!("pages/{id}"), self.progress);
            let files = self
                .client
                .take_files(&record.page, self.folder, self.progress, again)?;
            let mut found = Found {
                files,
                has_all_blocks: true,
            };
            let blocks = self.blocks(id, &mut found, 0)?;
            record.content = Some(PageContent::new(
                &record.page,
                blocks,
                found.has_all_blocks,
                found.files,
            ));
        }
        self.folder.keep_page(id, &record)?;
        if let Some(content) = &record.content {
            self.follow(&content.blocks, id);
        }
        Ok(true)
    }

    /// Reads the values that a page leaves out because there are many.
    fn complete(&self, page: &Id, object: &mut Value) -> Result<()> {
        let Some(properties) = object["properties"].as_object_mut() else {
            return Ok(());
        };
        for property in properties.values_mut() {
            let kind = property["type"].as_str().unwrap_or_default().to_owned();
            if !matches!(&*kind, "relation" | "people" | "rich_text" | "title") {
                continue;
            }
            let count = property[&kind].as_array().map_or(0, Vec::len);
            if property["has_more"] != true && count < MOST_VALUES {
                continue;
            }
            // It comes encoded, as an address needs it.
            let id = property["id"].as_str().unwrap_or_default();
            if !is_in_address(id) {
                return Err(unreadable(tr!("the id of a property")));
            }
            let path = format!("pages/{page}/properties/{id}");
            let mut values = Vec::new();
            self.client.list(&path, self.progress, |mut item| {
                values.push(item[&kind].take());
                Ok(())
            })?;
            property[&kind] = Value::Array(values);
            property["has_more"] = Value::Bool(false);
        }
        Ok(())
    }

    fn blocks(&self, parent: &Id, found: &mut Found, depth: usize) -> Result<Vec<Block>> {
        let mut blocks = Vec::new();
        let path = format!("blocks/{parent}/children");
        self.client.list(&path, self.progress, |block| {
            blocks.push(Block {
                block,
                children: Vec::new(),
            });
            Ok(())
        })?;
        for block in &mut blocks {
            let Some(id) = Id::of(&block.block) else {
                continue;
            };
            found.files.extend(self.client.take_files(
                &block.block,
                self.folder,
                self.progress,
                || self.client.get(&format!("blocks/{id}"), self.progress),
            )?);
            let is_own = matches!(
                block.block["type"].as_str(),
                Some("child_page" | "child_database")
            );
            if block.block["has_children"] != true || is_own || depth == DEEPEST {
                continue;
            }
            match self.blocks(&id, found, depth + 1) {
                Ok(children) => block.children = children,
                // Such as a copy of a synced block whose original is not shared.
                Err(error) if error.is_of_one() => {
                    found.has_all_blocks = false;
                    self.report(&id, &error);
                }
                Err(error) => return Err(error),
            }
        }
        Ok(blocks)
    }

    /// Adds the pages and databases that are in a page.
    fn follow(&self, blocks: &[Block], page: &Id) {
        for block in blocks {
            if let Some(id) = Id::of(&block.block) {
                match block.block["type"].as_str() {
                    Some("child_page") => self.add_page(id, Some(page)),
                    Some("child_database") => self.add_database(id, Some(page)),
                    _ => {}
                }
            }
            self.follow(&block.children, page);
        }
    }

    fn report(&self, id: &Id, error: &Error) {
        self.queue.lock().summary.problems.push(Problem {
            id: id.clone(),
            reason: error.to_string(),
        });
    }

    /// Brings a database with its rows. It is not brought when nobody wants a table of it.
    fn database(&self, id: &Id) -> Result<bool> {
        let path = format!("databases/{id}");
        let database = self.client.get(&path, self.progress)?;
        if database["in_trash"] == true {
            return Ok(false);
        }
        let all = database["data_sources"].as_array();
        let all = all.map_or(&[][..], Vec::as_slice);
        let mut sources = Vec::new();
        for source in all {
            let Some(source) = Id::of(source).filter(|source| !self.excluded.contains(source))
            else {
                continue;
            };
            match self.source(&source, id) {
                Ok(source) => sources.push(source),
                Err(error) if error.is_of_one() => self.report(&source, &error),
                Err(error) => return Err(error),
            }
        }
        if sources.is_empty() && !all.is_empty() {
            return Ok(false);
        }
        let views = match self.views(id) {
            Ok(views) => views,
            // The rows are worth having without them.
            Err(error) if error.is_of_one() => {
                self.report(id, &error);
                Vec::new()
            }
            Err(error) => return Err(error),
        };
        // A database that only shows those of others has nothing but views.
        if sources.is_empty() && views.is_empty() {
            return Ok(false);
        }
        let again = || self.client.get(&path, self.progress);
        let files = self
            .client
            .take_files(&database, self.folder, self.progress, again)?;
        let record = DatabaseRecord {
            database,
            sources,
            views,
            files,
        };
        self.folder.keep_database(id, &record)?;
        Ok(true)
    }

    fn views(&self, database: &Id) -> Result<Vec<Value>> {
        let mut ids = Vec::new();
        let path = format!("views?database_id={database}");
        self.client.list(&path, self.progress, |view| {
            ids.extend(Id::of(&view));
            Ok(())
        })?;
        let read = |id: &Id| self.client.get(&format!("views/{id}"), self.progress);
        ids.iter().map(read).collect()
    }

    fn source(&self, id: &Id, database: &Id) -> Result<SourceRecord> {
        let path = format!("data_sources/{id}");
        let source = self.client.get(&path, self.progress)?;
        let properties = source["properties"].as_object();
        let properties = properties.into_iter().flat_map(|all| all.values());
        let ids = properties.filter_map(|property| property["id"].as_str());
        // Without them, rows only have their title. Notion takes so many for one page, and does not
        // say how many for a query, so with more of them each row is asked for on its own.
        let wanted: Vec<_> = ids
            .filter(|id| is_in_address(id))
            .map(|id| format!("filter_properties={id}"))
            .collect();
        let has_all = wanted.len() <= MOST_PROPERTIES;
        let wanted = if has_all { &*wanted } else { &[] };
        let path = format!("{path}/query?{}", wanted.join("&"));
        let mut rows = Vec::new();
        let mut known = HashSet::new();
        let mut since: Option<String> = None;
        // One query gives at most 10,000 rows, so the next one begins where it ended.
        loop {
            let mut last = None;
            let is_whole =
                self.client
                    .query(&path, query(since.as_deref()), self.progress, |page| {
                        last = page["created_time"].as_str().map(str::to_owned);
                        let Some(row) = Id::of(&page).filter(|row| !self.excluded.contains(row))
                        else {
                            return Ok(());
                        };
                        if !known.insert(row.clone()) {
                            return Ok(());
                        }
                        rows.push(row.clone());
                        if self.is_new(&row, Some(database)) {
                            let record = self.know_page(&row, page)?;
                            self.folder.keep_page(&row, &record)?;
                            self.add(Job::Page {
                                id: row,
                                is_known: has_all,
                            });
                        }
                        Ok(())
                    })?;
            if is_whole {
                break;
            }
            if last.is_none() || last == since {
                let reason = tr!("Notion did not give all rows of this database").to_string();
                let problem = Problem {
                    id: id.clone(),
                    reason,
                };
                self.queue.lock().summary.problems.push(problem);
                break;
            }
            since = last;
        }
        Ok(SourceRecord { source, rows })
    }
}

fn query(since: Option<&str>) -> Map<String, Value> {
    let mut query = Map::new();
    query.insert("result_type".to_owned(), json!("page"));
    let sorts = json!([{"timestamp": "created_time", "direction": "ascending"}]);
    query.insert("sorts".to_owned(), sorts);
    if let Some(since) = since {
        let filter = json!({
            "timestamp": "created_time",
            "created_time": {"on_or_after": since},
        });
        query.insert("filter".to_owned(), filter);
    }
    query
}

/// Whether an id of a property can go into an address as it is.
fn is_in_address(id: &str) -> bool {
    let is_plain = |byte: u8| byte.is_ascii_alphanumeric() || b"%-_.~".contains(&byte);
    !id.is_empty() && !id.starts_with('.') && id.bytes().all(is_plain)
}
