use std::{
    collections::HashSet,
    fs::{self, File, FileTimes},
    io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
};

use markdown::{BlockKind, Document, Section};
use notes_index::{IncomingError, IncomingLinks, Snapshot, in_parallel};
use vault::{Vault, VaultPath, decode, encode_like};

use crate::{Finding, Findings, LeftOut, LeftOutReason, Preferences, Source, source::SourceFile};

/// What an import did.
#[derive(Clone, Debug)]
pub struct Import {
    pub notes: usize,
    pub attachments: usize,
    pub preferences: Preferences,
    pub findings: Findings,
    pub left_out: Vec<LeftOut>,
}

/// How far an import is. Another thread can watch it, and stop it.
#[derive(Debug, Default)]
pub struct Progress {
    done: AtomicUsize,
    is_cancelled: AtomicBool,
}

impl Progress {
    /// How many files are copied.
    pub fn done(&self) -> usize {
        self.done.load(Ordering::Relaxed)
    }

    pub fn cancel(&self) {
        self.is_cancelled.store(true, Ordering::Relaxed);
    }

    fn check(&self) -> Result<(), ImportError> {
        match self.is_cancelled.load(Ordering::Relaxed) {
            true => Err(ImportError::Cancelled),
            false => Ok(()),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    #[error("the import was cancelled")]
    Cancelled,
    #[error(transparent)]
    Vault(#[from] vault::Error),
    #[error(transparent)]
    Links(#[from] IncomingError),
    #[error("could not write {}: {source}", .location.display())]
    Write {
        location: PathBuf,
        source: io::Error,
    },
}

/// Copies every file of `source` into the new folder `folder` of `vault`. The folder appears when
/// everything is in it, and not at all when this fails or is cancelled.
///
/// `files` is what the index knows of `vault`, to keep links from leading to notes that were there
/// before.
pub fn import(
    source: &Source,
    vault: &Vault,
    files: &Snapshot,
    folder: &VaultPath,
    progress: &Progress,
) -> Result<Import, ImportError> {
    let paths = source.files.iter().map(|file| &file.path);
    let links = IncomingLinks::new(files, folder, paths)?;
    let templates: HashSet<_> = source.template_paths().into_iter().collect();
    let copied = vault.import_folder(folder, |target| {
        for folder in &source.folders {
            let location = target.join(folder.as_str());
            fs::create_dir_all(&location).map_err(|source| write_error(&location, source))?;
        }
        let copy = |file: &&SourceFile| {
            progress.check()?;
            let copied = copy_file(file, &links, target, templates.contains(&file.path));
            progress.done.fetch_add(1, Ordering::Relaxed);
            // The others stop too.
            copied.inspect_err(|_| progress.cancel())
        };
        let (files, same_names) = split_same_names(&source.files);
        let mut copied = in_parallel(&files, copy);
        copied.extend(same_names.iter().map(copy));
        let failure = copied.iter().position(
            |copied| matches!(copied, Err(error) if !matches!(error, ImportError::Cancelled)),
        );
        if let Some(failure) = failure {
            copied.swap(0, failure);
        }
        let copied = copied.into_iter().collect::<Result<Vec<_>, _>>()?;
        progress.check()?;
        Ok::<_, ImportError>(copied)
    })?;

    let mut import = Import {
        notes: 0,
        attachments: 0,
        preferences: Preferences::default(),
        findings: Findings::default(),
        left_out: source.left_out.clone(),
    };
    let mut templates = Vec::new();
    for copied in copied {
        match copied {
            Copied::Note { findings, template } => {
                import.notes += 1;
                import.findings.merge(findings);
                templates.extend(template);
            }
            Copied::Attachment(finding) => {
                import.attachments += 1;
                if let Some((finding, path)) = finding {
                    import.findings.add(finding, path.as_str());
                }
            }
            Copied::Not(left_out) => import.left_out.push(left_out),
        }
    }
    let (preferences, findings) = source.preferences_in(folder, templates);
    import.preferences = preferences;
    import.findings.merge(findings);
    Ok(import)
}

/// Files whose names differ only in case come last and one by one, because there is room for only
/// one of them where the disk ignores case.
fn split_same_names(files: &[SourceFile]) -> (Vec<&SourceFile>, Vec<&SourceFile>) {
    let mut names = HashSet::new();
    let is_first = |file: &&SourceFile| names.insert(file.path.as_str().to_lowercase());
    files.iter().partition(is_first)
}

enum Copied {
    Note {
        findings: Findings,
        /// The path in the other vault, and the text.
        template: Option<(VaultPath, String)>,
    },
    Attachment(Option<(Finding, VaultPath)>),
    Not(LeftOut),
}

fn copy_file(
    file: &SourceFile,
    links: &IncomingLinks,
    target: &Path,
    is_template: bool,
) -> Result<Copied, ImportError> {
    let path = &file.path;
    let target = target.join(path.as_str());
    let leave_out = |reason| {
        let path = path.as_str().to_owned();
        Ok(Copied::Not(LeftOut { path, reason }))
    };
    if fs::symlink_metadata(&target).is_ok() {
        return leave_out(LeftOutReason::DuplicateName);
    }
    let unreadable = |error: io::Error| leave_out(LeftOutReason::Unreadable(error.to_string()));
    let name = path.name().to_lowercase();
    let is_drawing = name.ends_with(".excalidraw") || name.ends_with(".excalidraw.md");
    if is_drawing || !path.is_markdown() {
        if let Err(error) = fs::copy(&file.location, &target) {
            return match File::open(&file.location) {
                Err(error) => unreadable(error),
                Ok(_) => Err(write_error(&target, error)),
            };
        }
        keep_times(&file.location, &target);
        let finding = if is_drawing {
            Some(Finding::Excalidraw)
        } else {
            name.ends_with(".canvas").then_some(Finding::Canvas)
        };
        return Ok(Copied::Attachment(
            finding.map(|finding| (finding, path.clone())),
        ));
    }

    let bytes = match fs::read(&file.location) {
        Ok(bytes) => bytes,
        Err(error) => return unreadable(error),
    };
    let mut findings = Findings::default();
    let mut template = None;
    let mut changed = None;
    if let Ok(text) = decode(bytes.clone()) {
        let (patch, unwritable) = links.patch(path, &text)?;
        for link in unwritable {
            findings.add(Finding::Link, format!("{} in {}", link.text, link.path));
        }
        inspect(path, &text, &mut findings);
        let new = (!patch.is_empty()).then(|| patch.apply(&text));
        if is_template {
            let text = new.as_deref().unwrap_or(&text);
            template = Some((path.clone(), text.to_owned()));
        }
        changed = new.map(|new| encode_like(&bytes, &new).into_owned());
    }
    fs::write(&target, changed.unwrap_or(bytes)).map_err(|error| write_error(&target, error))?;
    keep_times(&file.location, &target);
    Ok(Copied::Note { findings, template })
}

fn write_error(location: &Path, source: io::Error) -> ImportError {
    ImportError::Write {
        location: location.to_owned(),
        source,
    }
}

/// Notes that sort by date keep their order.
fn keep_times(original: &Path, copy: &Path) {
    let keep = || {
        let metadata = fs::metadata(original)?;
        let times = FileTimes::new().set_modified(metadata.modified()?);
        #[cfg(target_vendor = "apple")]
        let times = std::os::darwin::fs::FileTimesExt::set_created(times, metadata.created()?);
        #[cfg(windows)]
        let times = std::os::windows::fs::FileTimesExt::set_created(times, metadata.created()?);
        File::options().write(true).open(copy)?.set_times(times)
    };
    let kept: io::Result<()> = keep();
    if let Err(error) = kept {
        log::warn!("could not keep the times of {}: {error}", copy.display());
    }
}

/// Looks for what only the plugins of Obsidian understand.
fn inspect(path: &VaultPath, text: &str, findings: &mut Findings) {
    if text.contains("<%") {
        findings.add(Finding::Templater, path.as_str());
    }
    let Ok(document) = Document::parse(text) else {
        return;
    };
    let mut queries = Vec::new();
    for section in document.sections() {
        for block in section.blocks() {
            add_queries(section, block, text, &mut queries);
        }
    }
    if !queries.is_empty() {
        findings.add(Finding::Dataview, path.as_str());
    }
    if queries.iter().any(|query| names_folder(query)) {
        findings.add(Finding::DataviewFolder, path.as_str());
    }
}

/// Finds the text of each query for the plugin Dataview in a block.
fn add_queries(
    section: Section<'_>,
    block: &markdown::Block,
    text: &str,
    queries: &mut Vec<String>,
) {
    if let BlockKind::Code(code) = &block.kind {
        let info = code.fence.map(|fence| &text[section.resolve(fence.info)]);
        let language = info.and_then(|info| info.split_whitespace().next());
        let is_query = language.is_some_and(|language| {
            let names = ["dataview", "dataviewjs"];
            names.iter().any(|name| language.eq_ignore_ascii_case(name))
        });
        if is_query {
            let lines = code.lines.iter();
            let lines = lines.map(|line| &text[section.resolve(line.span)]);
            queries.push(lines.collect::<Vec<_>>().join("\n"));
        }
        return;
    }
    for (section, child) in section.children(block) {
        add_queries(section, child, text, queries);
    }
}

/// Whether a query takes its notes from a folder, which it names in double quotes after `FROM`, or
/// inside the quotes of `dv.pages('"Folder"')`.
fn names_folder(query: &str) -> bool {
    const AFTER_SOURCE: [&str; 5] = ["where", "sort", "group", "flatten", "limit"];
    let query = query.to_lowercase();
    let mut words = query.split_whitespace();
    let from = words.by_ref().any(|word| word == "from");
    let mut source = words.take_while(|word| !AFTER_SOURCE.contains(word));
    if from && source.any(|word| word.contains('"')) {
        return true;
    }
    let mut calls = ["dv.pages(", "dv.pagepaths("]
        .into_iter()
        .flat_map(|call| query.split(call).skip(1));
    calls.any(|call| {
        let source = call.trim_start();
        ["'", "`"].iter().any(|quote| {
            let source = source.strip_prefix(quote);
            let source = source.and_then(|source| source.split(quote).next());
            source.is_some_and(|source| source.contains('"'))
        })
    })
}
