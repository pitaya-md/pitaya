use std::{fs, path::Path};

use import::{Findings, ImportError, LeftOut, LeftOutReason, Progress, fill_folder};
use notes_index::{IncomingLinks, Snapshot};
use vault::{Vault, VaultPath};

use crate::{Finding, Source, archive::is_exceeded, convert, source::SourceFile};

/// More than this is not a page that anyone wrote.
const LARGEST_PAGE: u64 = 64 << 20;

/// What an import did.
#[derive(Clone, Debug)]
pub struct Import {
    pub notes: usize,
    pub attachments: usize,
    pub findings: Findings<Finding>,
    pub left_out: Vec<LeftOut>,
}

/// Writes every page of `source` as a note into the new folder `folder` of `vault`, with the files
/// that belong to them. The folder appears when everything is in it, and not at all when this fails or
/// is cancelled.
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
    let write = |file: &SourceFile, target: &Path| match file.title {
        Some(_) => write_note(source, &links, folder, file, target),
        None => {
            let copied = source.archives[file.archive].copy(&file.entry, target, &source.allowance);
            Ok(copied?.map(|()| None))
        }
    };
    let files = &source.files;
    let filled = fill_folder(vault, folder, &source.folders, files, progress, write)?;

    let mut import = Import {
        notes: 0,
        attachments: 0,
        findings: Findings::default(),
        left_out: source.left_out.clone(),
    };
    import.left_out.extend(filled.left_out);
    for written in filled.written {
        match written {
            Some(findings) => {
                import.notes += 1;
                import.findings.merge(findings);
            }
            None => import.attachments += 1,
        }
    }
    Ok(import)
}

fn write_note(
    source: &Source,
    links: &IncomingLinks,
    folder: &VaultPath,
    file: &SourceFile,
    target: &Path,
) -> Result<Result<Option<Findings<Finding>>, LeftOutReason>, ImportError> {
    let unreadable = |reason: String| Ok(Err(LeftOutReason::Unreadable(reason)));
    let archive = &source.archives[file.archive];
    let html = match archive.read(&file.entry, LARGEST_PAGE + 1, &source.allowance) {
        Ok(html) if html.len() as u64 > LARGEST_PAGE => {
            return unreadable("the page is too large".to_owned());
        }
        Ok(html) => html,
        Err(error) if is_exceeded(&error) => return Err(ImportError::TooLarge),
        Err(error) => return unreadable(error.to_string()),
    };
    let (text, findings) = match convert::note(source, links, folder, file, &html) {
        Ok(note) => note,
        Err(error) => return unreadable(error.to_string()),
    };
    fs::write(target, text).map_err(|error| ImportError::write(target, error))?;
    Ok(Ok(Some(findings)))
}
