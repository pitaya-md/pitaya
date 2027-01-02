use language::{Text, tr};
use std::{
    fs::{self, File},
    path::Path,
};

use notes_index::IncomingLinks;
use vault::{decode, encode_like};

use crate::{
    Findings, Import, ImportError, LeftOutReason, Target, Tree, TreeFile, Written, keep_times,
};

const LOST_LINK: Text = tr!("Links that could not be kept right");

impl Tree {
    /// Brings a folder with notes in Markdown as it is, with their links right in the new place. What is
    /// there when it stops before the end stays.
    pub fn bring(&self, app: &str, target: &Target) -> Result<Import, ImportError> {
        let plan = target.plan(&self.files)?;
        let write = |file: &TreeFile, location: &Path| bring(file, &plan.links, location);
        let (mut import, written) = target.bring(&plan, &self.files, &self.folders, write)?;
        written
            .into_iter()
            .for_each(|own| import.findings.merge(own));
        import.left_out.extend(self.left_out.iter().cloned());
        import.report(app, "", target);
        Ok(import)
    }
}

fn bring(file: &TreeFile, links: &IncomingLinks, target: &Path) -> Written<Findings<Text>> {
    let mut findings = Findings::default();
    if !file.path.is_markdown() {
        return Ok(copy(&file.location, target)?.map(|()| (findings, Vec::new())));
    }
    let bytes = match fs::read(&file.location) {
        Ok(bytes) => bytes,
        Err(error) => return Ok(Err(LeftOutReason::Unreadable(error.to_string()))),
    };
    let mut needs = Vec::new();
    let mut changed = None;
    if let Ok(text) = decode(bytes.clone()) {
        let (patch, unwritable) = links.patch(&file.path, &text);
        for link in unwritable {
            findings.add(
                LOST_LINK,
                tr!("{name} in {place}", name = link.text, place = link.path),
            );
        }
        let text = patch.apply(&text);
        needs = links.attachments(&file.path, &text);
        changed = Some(encode_like(&bytes, &text).into_owned());
    }
    fs::write(target, changed.unwrap_or(bytes))
        .map_err(|error| ImportError::write(target, error))?;
    keep_times(&file.location, target);
    Ok(Ok((findings, needs)))
}

/// Copies a file with its times, and tells a file that cannot be read from a disk that is full.
pub fn copy(original: &Path, target: &Path) -> Result<Result<(), LeftOutReason>, ImportError> {
    if let Err(error) = fs::copy(original, target) {
        return match File::open(original) {
            Err(error) => Ok(Err(LeftOutReason::Unreadable(error.to_string()))),
            Ok(_) => Err(ImportError::write(target, error)),
        };
    }
    keep_times(original, target);
    Ok(Ok(()))
}
