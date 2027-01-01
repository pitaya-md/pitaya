use std::{
    collections::HashSet,
    fs::{self, File},
    io,
    path::Path,
};

use import::{Findings, ImportError, LeftOut, LeftOutReason, Progress, fill_folder, keep_times};
use markdown::{BlockKind, Document, Section};
use notes_index::{IncomingLinks, Snapshot};
use vault::{Vault, VaultPath, decode, encode_like};

use crate::{Finding, Preferences, Source, source::SourceFile};

/// What an import did.
#[derive(Clone, Debug)]
pub struct Import {
    pub notes: usize,
    pub attachments: usize,
    pub preferences: Preferences,
    pub findings: Findings<Finding>,
    pub left_out: Vec<LeftOut>,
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
    let copy = |file: &SourceFile, target: &Path| {
        copy_file(file, &links, target, templates.contains(&file.path))
    };
    let filled = fill_folder(
        vault,
        folder,
        &source.folders,
        &source.files,
        progress,
        copy,
    )?;

    let mut import = Import {
        notes: 0,
        attachments: 0,
        preferences: Preferences::default(),
        findings: Findings::default(),
        left_out: source.left_out.clone(),
    };
    import.left_out.extend(filled.left_out);
    let mut templates = Vec::new();
    for copied in filled.written {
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
        }
    }
    let (preferences, findings) = source.preferences_in(folder, templates);
    import.preferences = preferences;
    import.findings.merge(findings);
    Ok(import)
}

enum Copied {
    Note {
        findings: Findings<Finding>,
        /// The path in the other vault, and the text.
        template: Option<(VaultPath, String)>,
    },
    Attachment(Option<(Finding, VaultPath)>),
}

fn copy_file(
    file: &SourceFile,
    links: &IncomingLinks,
    target: &Path,
    is_template: bool,
) -> Result<Result<Copied, LeftOutReason>, ImportError> {
    let path = &file.path;
    let unreadable = |error: io::Error| Ok(Err(LeftOutReason::Unreadable(error.to_string())));
    let name = path.name().to_lowercase();
    let is_drawing = name.ends_with(".excalidraw") || name.ends_with(".excalidraw.md");
    if is_drawing || !path.is_markdown() {
        if let Err(error) = fs::copy(&file.location, target) {
            return match File::open(&file.location) {
                Err(error) => unreadable(error),
                Ok(_) => Err(ImportError::write(target, error)),
            };
        }
        keep_times(&file.location, target);
        let finding = if is_drawing {
            Some(Finding::Excalidraw)
        } else {
            name.ends_with(".canvas").then_some(Finding::Canvas)
        };
        let finding = finding.map(|finding| (finding, path.clone()));
        return Ok(Ok(Copied::Attachment(finding)));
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
    fs::write(target, changed.unwrap_or(bytes))
        .map_err(|error| ImportError::write(target, error))?;
    keep_times(&file.location, target);
    Ok(Ok(Copied::Note { findings, template }))
}

/// Looks for what only the plugins of Obsidian understand.
fn inspect(path: &VaultPath, text: &str, findings: &mut Findings<Finding>) {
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
