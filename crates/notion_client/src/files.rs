//! The files that Notion keeps for a page or a block. A file somewhere else on the web stays a link.

use std::{
    io::{self, Read, Write},
    time::{Duration, Instant},
};

use language::tr;
use percent_encoding::percent_decode_str;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use url::Url;

use crate::{
    Client, Error, Id, Progress, Result,
    client::{ATTEMPTS, unreadable},
    folder::Folder,
};

const LARGEST_FILE: u64 = 1 << 30;
const CHUNK: usize = 64 * 1024;
/// A file that took this long and did not come is not asked for again.
const LONGEST_TRY: Duration = Duration::from_secs(10 * 60);

/// A file of a page, a block or a database.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredFile {
    /// The object that has it.
    pub of: Id,
    /// Where in the object it is: `icon`, `cover`, `file`, or the id of a property and a number.
    pub place: String,
    /// As Notion calls it. It comes from the web, so it is not a safe name for a file.
    pub name: String,
    pub state: FileState,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileState {
    /// Its name in the folder of the download.
    Here(String),
    TooLarge,
    /// The files before it took all the room that an import may take.
    NoRoom,
    Failed(String),
}

pub(crate) struct Hosted {
    pub place: String,
    pub name: String,
    address: String,
}

/// The files of a page, a database or a block that are on the servers of Notion.
pub(crate) fn hosted(object: &Value) -> Vec<Hosted> {
    let mut files = Vec::new();
    let mut add = |place: String, file: &Value| {
        if file["type"] != "file" {
            return;
        }
        let Some(address) = file["file"]["url"].as_str() else {
            return;
        };
        let name = file["name"].as_str().filter(|name| !name.is_empty());
        let name = name.map(str::to_owned).or_else(|| name_in(address));
        files.push(Hosted {
            place,
            name: name.unwrap_or_else(|| "file".to_owned()),
            address: address.to_owned(),
        });
    };
    let kind = object["type"].as_str().unwrap_or_default();
    if object["object"] == "block" {
        add("file".to_owned(), &object[kind]);
        add("icon".to_owned(), &object[kind]["icon"]);
        return files;
    }
    add("icon".to_owned(), &object["icon"]);
    add("cover".to_owned(), &object["cover"]);
    let properties = object["properties"].as_object();
    for property in properties
        .into_iter()
        .flat_map(|properties| properties.values())
    {
        let id = property["id"].as_str().unwrap_or_default();
        let values = property["files"].as_array().into_iter().flatten();
        for (index, file) in values.enumerate() {
            add(format!("{id}/{index}"), file);
        }
    }
    files
}

fn name_in(address: &str) -> Option<String> {
    let url = Url::parse(address).ok()?;
    let name = url.path_segments()?.next_back()?;
    let name = percent_decode_str(name).decode_utf8_lossy().into_owned();
    (!name.is_empty()).then_some(name)
}

impl Client {
    /// Takes the files of `object` into `folder`. `again` reads the object once more, for when its
    /// addresses are too old: they work for an hour.
    pub(crate) fn take_files(
        &self,
        object: &Value,
        folder: &Folder,
        progress: &Progress,
        again: impl Fn() -> Result<Value>,
    ) -> Result<Vec<StoredFile>> {
        let Some(of) = Id::of(object) else {
            return Ok(Vec::new());
        };
        let mut files = Vec::new();
        let mut newer: Option<Vec<Hosted>> = None;
        for (index, file) in hosted(object).into_iter().enumerate() {
            let stored = format!("{of}-{index}");
            let current = newer.as_ref().and_then(|newer| same(newer, &file));
            let address = current.map_or(&file.address, |file| &file.address);
            let mut state = self.take_file(address, &stored, folder, progress);
            if matches!(state, Err(Error::NotShared)) && newer.is_none() {
                let read = match again() {
                    Ok(object) => hosted(&object),
                    // Gone from Notion in the meantime, and with it only this file.
                    Err(error) if error.is_of_one() => Vec::new(),
                    Err(error) => return Err(error),
                };
                let read = newer.insert(read);
                if let Some(file) = same(read, &file) {
                    state = self.take_file(&file.address, &stored, folder, progress);
                }
            }
            let state = match state {
                Ok(state) => state,
                Err(error) if error.is_of_one() => lost(),
                Err(Error::Busy | Error::Unreachable(_)) => {
                    // Without Notion, every other file would be waited for too.
                    match self.account(progress) {
                        Err(error) if !error.is_of_one() => return Err(error),
                        _ => lost(),
                    }
                }
                Err(error) => return Err(error),
            };
            if matches!(state, FileState::Here(_)) {
                progress.add_file();
            }
            files.push(StoredFile {
                of: of.clone(),
                place: file.place,
                name: file.name,
                state,
            });
        }
        Ok(files)
    }

    fn take_file(
        &self,
        address: &str,
        name: &str,
        folder: &Folder,
        progress: &Progress,
    ) -> Result<FileState> {
        let mut attempt = 1;
        loop {
            let start = Instant::now();
            let mut size = 0;
            let taken = self.try_file(address, name, folder, progress, &mut size);
            if !matches!(taken, Ok(FileState::Here(_))) {
                folder.give_back(size);
            }
            match taken {
                Err(Error::Busy | Error::Unreachable(_))
                    if attempt < ATTEMPTS && start.elapsed() < LONGEST_TRY =>
                {
                    self.rest(attempt, progress)?;
                    attempt += 1;
                }
                taken => return taken,
            }
        }
    }

    /// `size` is how much room of `folder` it took, also when it does not work.
    fn try_file(
        &self,
        address: &str,
        name: &str,
        folder: &Folder,
        progress: &Progress,
        size: &mut u64,
    ) -> Result<FileState> {
        let answer = self.file(address, progress)?;
        match answer.status {
            200 => {}
            // What the servers say about an address that is too old.
            400 | 401 | 403 | 404 | 410 => return Err(Error::NotShared),
            429 | 500..=599 => return Err(Error::Busy),
            _ => return Err(unreadable(tr!("a file"))),
        }
        let (mut target, path) = folder.new_file()?;
        let mut body = answer.body;
        let mut chunk = vec![0; CHUNK];
        loop {
            progress.check()?;
            let count = match body.read(&mut chunk) {
                Ok(0) => break,
                Ok(count) => count,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(Error::Unreachable(error.to_string())),
            };
            if *size + count as u64 > LARGEST_FILE {
                return Ok(FileState::TooLarge);
            }
            if !folder.has_room(count as u64) {
                return Ok(FileState::NoRoom);
            }
            *size += count as u64;
            let written = target.write_all(&chunk[..count]);
            written.map_err(|error| Error::disk(&path, error))?;
        }
        folder.keep_file(target, name)?;
        Ok(FileState::Here(name.to_owned()))
    }
}

fn lost() -> FileState {
    FileState::Failed(tr!("Notion did not give the file").to_string())
}

fn same<'a>(files: &'a [Hosted], wanted: &Hosted) -> Option<&'a Hosted> {
    files.iter().find(|file| file.place == wanted.place)
}
