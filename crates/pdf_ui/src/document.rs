use language::tr;
use std::{sync::Arc, time::Duration};

use gpui::{
    App, AppContext, BorrowAppContext, Context, Entity, EntityId, Global, RenderImage,
    SharedString, Subscription, Task, WeakEntity,
};
use image::{Frame, RgbaImage};
use pdf::{Drawing, Failure, OutlineEntry, PageSize, PageText, PixelSize, Reader};
use rustc_hash::{FxHashMap, FxHashSet};
use vault::{Change, Vault, VaultEvent, VaultPath};
use workspace::{OpenVault, OpenVaultEvent, moved_path};
use zeroize::Zeroizing;

use crate::PdfLaunch;

/// How long the process stays when nobody asks for anything. A page that is needed later starts it
/// again.
const REST: Duration = Duration::from_secs(30);

/// One file, for everything that shows it.
pub struct PdfDocument {
    vault: Entity<OpenVault>,
    path: VaultPath,
    password: Zeroizing<String>,
    state: State,
    /// `None` before the first page is asked for, while it works, and after a rest.
    reader: Option<Reader>,
    /// Counts how often the file started over. An answer about an earlier one says nothing.
    round: usize,
    work: Option<Task<()>>,
    rest: Option<Task<()>>,
    wants: FxHashMap<EntityId, Wants>,
    pictures: FxHashMap<usize, Vec<Picture>>,
    texts: FxHashMap<usize, Arc<PageText>>,
    outline: Outline,
    broken: FxHashSet<usize>,
    _subscription: Subscription,
}

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    Opening,
    Open(Arc<[PageSize]>),
    NeedsPassword {
        /// Whether one was given that is wrong.
        is_wrong: bool,
    },
    Failed(SharedString),
}

/// The table of contents that the file brings along.
#[derive(Clone, Debug, Default)]
pub enum Outline {
    #[default]
    Unread,
    /// Without entries when the file has none.
    Read(Arc<[OutlineEntry]>),
    Broken,
}

/// What a view needs now. What comes first is done first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Wants {
    pub pictures: Vec<(usize, PixelSize)>,
    /// Small ones, for a list of the pages.
    pub thumbnails: Vec<(usize, PixelSize)>,
    pub texts: Vec<usize>,
    pub outline: bool,
}

struct Picture {
    size: PixelSize,
    image: Arc<RenderImage>,
}

#[derive(Clone, Copy, Debug)]
enum Job {
    Open,
    Draw(usize, PixelSize),
    Text(usize),
    Outline,
}

enum Answer {
    Opened,
    Drawn(Drawing),
    Text(PageText),
    Outline(Vec<OutlineEntry>),
}

#[derive(Debug, thiserror::Error)]
enum Problem {
    #[error(transparent)]
    File(#[from] vault::Error),
    #[error(transparent)]
    Reader(#[from] pdf::Error),
    #[error("{}", tr!("this program cannot read PDF files"))]
    NoLaunch,
}

/// What a new process needs.
struct Source {
    vault: Vault,
    path: VaultPath,
    launch: Option<PdfLaunch>,
    password: Zeroizing<String>,
}

impl Source {
    fn open(&self) -> Result<Reader, Problem> {
        let PdfLaunch(launch) = self.launch.as_ref().ok_or(Problem::NoLaunch)?;
        let file = self.vault.read_bytes(&self.path)?;
        Ok(Reader::open(launch, file.bytes, &self.password)?)
    }
}

#[derive(Default)]
struct OpenDocuments(Vec<WeakEntity<PdfDocument>>);

impl Global for OpenDocuments {}

impl PdfDocument {
    /// The document of a file, which is the same one for all that show the file.
    pub fn of(vault: &Entity<OpenVault>, path: &VaultPath, cx: &mut App) -> Entity<Self> {
        cx.default_global::<OpenDocuments>();
        cx.update_global(|documents: &mut OpenDocuments, cx| {
            documents.0.retain(|document| document.upgrade().is_some());
            let mut open = documents.0.iter().filter_map(WeakEntity::upgrade);
            let found = open.find(|document| {
                let document = document.read(cx);
                document.vault == *vault && document.path == *path
            });
            found.unwrap_or_else(|| {
                let document = cx.new(|cx| Self::new(vault.clone(), path.clone(), cx));
                documents.0.push(document.downgrade());
                document
            })
        })
    }

    fn new(vault: Entity<OpenVault>, path: VaultPath, cx: &mut Context<Self>) -> Self {
        let subscription = cx.subscribe(&vault, |this, _, event, cx| match event {
            OpenVaultEvent::Moved { from, to } => {
                if let Some(path) = moved_path(&this.path, from, to) {
                    this.path = path;
                    cx.notify();
                }
            }
            OpenVaultEvent::Vault(event) => {
                if let VaultEvent::Changed { changes, .. } = &**event
                    && changes.iter().any(|change| {
                        matches!(change, Change::Added(entry) | Change::Modified { entry, .. }
                            if *entry.path() == this.path)
                    })
                {
                    this.broken.clear();
                    this.outline = Outline::Unread;
                    this.start_over(cx);
                }
            }
            _ => {}
        });
        Self {
            vault,
            path,
            password: Zeroizing::default(),
            state: State::Opening,
            reader: None,
            round: 0,
            work: None,
            rest: None,
            wants: FxHashMap::default(),
            pictures: FxHashMap::default(),
            texts: FxHashMap::default(),
            outline: Outline::Unread,
            broken: FxHashSet::default(),
            _subscription: subscription,
        }
    }

    pub fn path(&self) -> &VaultPath {
        &self.path
    }

    pub fn vault(&self) -> &Entity<OpenVault> {
        &self.vault
    }

    pub fn state(&self) -> &State {
        &self.state
    }

    /// The sizes of all pages, or none while the file is not open.
    pub fn pages(&self) -> Arc<[PageSize]> {
        match &self.state {
            State::Open(pages) => pages.clone(),
            _ => Arc::default(),
        }
    }

    /// The picture of a page that has this size, or the nearest to it while that is drawn.
    pub fn picture(&self, page: usize, size: PixelSize) -> Option<&Arc<RenderImage>> {
        let pictures = self.pictures.get(&page)?.iter();
        let nearest = pictures.min_by_key(|picture| picture.size.width.abs_diff(size.width))?;
        Some(&nearest.image)
    }

    pub fn text(&self, page: usize) -> Option<&Arc<PageText>> {
        self.texts.get(&page)
    }

    pub fn outline(&self) -> &Outline {
        &self.outline
    }

    /// Whether the page cannot be read.
    pub fn is_broken(&self, page: usize) -> bool {
        self.broken.contains(&page)
    }

    /// Whether a process runs for this file, or is about to.
    pub fn has_reader(&self) -> bool {
        self.reader.is_some() || self.work.is_some()
    }

    /// Says what a view needs, in place of what it said before.
    pub fn want(&mut self, view: EntityId, wants: Wants, cx: &mut Context<Self>) {
        if self.wants.get(&view) != Some(&wants) {
            self.wants.insert(view, wants);
            self.drop_pictures();
            self.work(cx);
        }
    }

    /// The view is gone.
    pub fn leave(&mut self, view: EntityId) {
        self.wants.remove(&view);
        self.drop_pictures();
    }

    /// Reads the file again after a problem, or because it is another one now.
    pub fn start_over(&mut self, cx: &mut Context<Self>) {
        self.round += 1;
        self.reader = None;
        self.work = None;
        self.state = State::Opening;
        self.pictures.clear();
        self.texts.clear();
        if !matches!(self.outline, Outline::Broken) {
            self.outline = Outline::Unread;
        }
        self.work(cx);
        cx.notify();
    }

    pub fn set_password(&mut self, password: Zeroizing<String>, cx: &mut Context<Self>) {
        self.password = password;
        self.start_over(cx);
    }

    fn drop_pictures(&mut self) {
        let wanted: FxHashSet<_> = self
            .wants
            .values()
            .flat_map(|wants| wants.pictures.iter().chain(&wants.thumbnails).copied())
            .collect();
        self.pictures.retain(|page, pictures| {
            let is_wanted = |picture: &Picture| wanted.contains(&(*page, picture.size));
            // An old one shows until the right one is there.
            let missing = wanted.iter().any(|(wanted, size)| {
                wanted == page && pictures.iter().all(|picture| picture.size != *size)
            });
            let largest = pictures.iter().map(|picture| picture.size.width).max();
            pictures.retain(|picture| {
                is_wanted(picture) || missing && Some(picture.size.width) == largest
            });
            !pictures.is_empty()
        });
    }

    fn next_job(&self) -> Option<Job> {
        let pages = match &self.state {
            State::Opening => return (!self.wants.is_empty()).then_some(Job::Open),
            State::Open(pages) => pages.len(),
            State::NeedsPassword { .. } | State::Failed(_) => return None,
        };
        let is_possible = |page: usize| page < pages && !self.broken.contains(&page);
        let pictures = self.wants.values().flat_map(|wants| &wants.pictures);
        let thumbnails = self.wants.values().flat_map(|wants| &wants.thumbnails);
        let mut missing = pictures.chain(thumbnails).filter(|(page, size)| {
            let drawn = self.pictures.get(page);
            is_possible(*page)
                && !drawn.is_some_and(|drawn| drawn.iter().any(|drawn| drawn.size == *size))
        });
        if let Some((page, size)) = missing.next() {
            return Some(Job::Draw(*page, *size));
        }
        if matches!(self.outline, Outline::Unread) && self.wants.values().any(|wants| wants.outline)
        {
            return Some(Job::Outline);
        }
        let mut texts = self.wants.values().flat_map(|wants| &wants.texts);
        let text = texts.find(|page| is_possible(**page) && !self.texts.contains_key(page))?;
        Some(Job::Text(*text))
    }

    /// Does what is wanted, one thing after the other.
    fn work(&mut self, cx: &mut Context<Self>) {
        if self.work.is_some() {
            return;
        }
        let Some(job) = self.next_job() else {
            if self.reader.is_some() {
                self.rest = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(REST).await;
                    this.update(cx, |this, _| this.reader = None).ok();
                }));
            }
            return;
        };
        self.rest = None;
        let reader = self.reader.take();
        let source = Source {
            vault: self.vault.read(cx).vault().clone(),
            path: self.path.clone(),
            launch: cx.try_global::<PdfLaunch>().cloned(),
            password: self.password.clone(),
        };
        let round = self.round;
        self.work = Some(cx.spawn(async move |this, cx| {
            let done = cx.background_spawn(async move {
                let mut reader = match reader {
                    Some(reader) => reader,
                    None => source.open()?,
                };
                let answer = match job {
                    Job::Open => Ok(Answer::Opened),
                    Job::Draw(page, size) => reader.draw(page, size).map(Answer::Drawn),
                    Job::Text(page) => reader.text(page).map(Answer::Text),
                    Job::Outline => reader.outline().map(Answer::Outline),
                };
                Ok((reader, answer))
            });
            let done = done.await;
            this.update(cx, |this, cx| {
                if this.round == round {
                    this.work = None;
                    this.finish(job, done);
                    this.work(cx);
                    cx.notify();
                }
            })
            .ok();
        }));
    }

    fn finish(&mut self, job: Job, done: Result<(Reader, Result<Answer, pdf::Error>), Problem>) {
        let (reader, answer) = match done {
            Ok(done) => done,
            Err(Problem::Reader(pdf::Error::Failed(Failure::NeedsPassword))) => {
                self.state = State::NeedsPassword {
                    is_wrong: !self.password.is_empty(),
                };
                return;
            }
            Err(problem) => return self.fail(&problem),
        };
        match (job, answer) {
            (Job::Draw(page, size), Ok(Answer::Drawn(drawing))) => {
                let (width, height) = (u32::from(size.width), u32::from(size.height));
                if let Some(pixels) = RgbaImage::from_raw(width, height, drawing.pixels) {
                    let image = Arc::new(RenderImage::new([Frame::new(pixels)]));
                    let pictures = self.pictures.entry(page).or_default();
                    pictures.push(Picture { size, image });
                    self.drop_pictures();
                }
            }
            (Job::Text(page), Ok(Answer::Text(text))) => {
                self.texts.insert(page, Arc::new(text));
            }
            (Job::Outline, Ok(Answer::Outline(entries))) => {
                self.outline = Outline::Read(entries.into());
            }
            (Job::Outline, Err(error)) => {
                log::warn!("the outline of {} cannot be read: {error}", self.path);
                self.outline = Outline::Broken;
                if error.is_final() {
                    return self.fail(&error.into());
                }
            }
            (Job::Draw(page, _) | Job::Text(page), Err(error)) => {
                log::warn!("page {} of {} cannot be read: {error}", page + 1, self.path);
                self.broken.insert(page);
                if error.is_final() {
                    // It starts again when the person asks for that, and then without this page.
                    return self.fail(&error.into());
                }
            }
            _ => self.state = State::Open(reader.pages().into()),
        }
        self.reader = Some(reader);
    }

    fn fail(&mut self, problem: &Problem) {
        log::warn!("{} cannot be shown: {problem}", self.path);
        let mut sentence = problem.to_string();
        if let Some(first) = sentence.get_mut(..1) {
            first.make_ascii_uppercase();
        }
        self.state = State::Failed(format!("{sentence}.").into());
    }
}
