use std::{io::Read, time::Duration};

use serde::Serialize;
use sync::{
    ContentHash, EventId, PublicKey, SyncPath, UserId, VaultId, VaultKey,
    wire::{
        BatchDecoder, BatchRequest, BatchStatus, ChangePage, Cleaned, FileVersion, HistoryUsage,
        Listing, RemoteFile, VaultOverview, WireError, WriteResult, parse_changes, parse_file,
        parse_file_list, parse_history, parse_write_result,
    },
};
use zeroize::Zeroizing;

use crate::{
    Client, CreatedInvite, Error, EventStream, Method, NewInvite, Result, TransportError,
    client::{Call, read_up_to, segment, with_query},
    events::EVENTS_TIMEOUT,
};

const PAGE: usize = 5000;
pub(crate) const TRANSFER_TIMEOUT: Duration = Duration::from_secs(10 * 60);
const MAX_FILE: u64 = 1024 * 1024 * 1024;
const CHUNK: usize = 64 * 1024;

/// The files of one vault on the server. It encrypts what it sends and decrypts what it gets, so
/// the server sees paths, sizes and hashes but no content.
#[derive(Clone)]
pub struct VaultFiles {
    pub(crate) client: Client,
    vault: VaultId,
    pub(crate) key: VaultKey,
}

#[derive(Debug)]
pub struct FileIndex {
    pub files: Listing<RemoteFile>,
    /// The latest event that the list includes.
    pub latest_event: Option<EventId>,
}

#[derive(Debug)]
pub struct Content {
    pub bytes: Vec<u8>,
    pub hash: ContentHash,
    pub version: u64,
}

impl Content {
    fn new(bytes: Vec<u8>, version: u64) -> Self {
        Self {
            hash: ContentHash::of(&bytes),
            bytes,
            version,
        }
    }
}

impl VaultFiles {
    pub fn new(client: Client, vault: VaultId, key: VaultKey) -> Self {
        Self { client, vault, key }
    }

    pub fn client(&self) -> &Client {
        &self.client
    }

    pub fn vault(&self) -> &VaultId {
        &self.vault
    }

    pub fn overview(&self) -> Result<VaultOverview> {
        self.client.overview(&self.vault)
    }

    /// Encrypts a text of a file for a place on this device that a person may hand to others.
    pub fn seal(&self, content: &[u8]) -> Result<Vec<u8>> {
        Ok(self.key.seal(content)?)
    }

    pub fn open(&self, sealed: &[u8]) -> Result<Vec<u8>> {
        Ok(self.key.open(sealed)?)
    }

    /// Shares the key of the vault with a member. Trust the public key before.
    pub fn share_key(&self, member: &UserId, key: &PublicKey) -> Result<()> {
        self.client
            .grant_vault_key(&self.vault, &self.key, member, key)
    }

    pub fn invite(&self, invite: &NewInvite) -> Result<CreatedInvite> {
        self.client.invite(&self.vault, &self.key, invite)
    }

    /// Lists the files that exist now, without the deleted ones.
    pub fn list(&self) -> Result<FileIndex> {
        self.list_files(false)
    }

    /// Lists the deleted files that the server still knows, among the ones that exist.
    pub fn list_with_deleted(&self) -> Result<FileIndex> {
        self.list_files(true)
    }

    fn list_files(&self, has_deleted: bool) -> Result<FileIndex> {
        let mut index = FileIndex {
            files: Listing {
                items: Vec::new(),
                rejected: Vec::new(),
            },
            latest_event: None,
        };
        let mut cursor: Option<String> = None;
        loop {
            let path = self.files_path(
                "/list",
                [
                    ("include_deleted", has_deleted.then(|| "true".to_owned())),
                    ("limit", Some(PAGE.to_string())),
                    ("cursor", cursor.clone()),
                ],
            );
            let response = self.client.send(&Call::new(Method::Get, path))?;
            if cursor.is_none() {
                index.latest_event = response
                    .header("X-Latest-Event-ID")
                    .map(str::parse)
                    .transpose()?;
            }
            let next = response.header("X-Next-Cursor").map(str::to_owned);
            let page = parse_file_list(&read_up_to(response.body, MAX_FILE)?)?;
            index.files.items.extend(page.items);
            index.files.rejected.extend(page.rejected);
            if next.is_none() || next == cursor {
                return Ok(index);
            }
            cursor = next;
        }
    }

    /// The current version of a file. A deleted file can be known as such or not at all.
    pub fn info(&self, path: &SyncPath) -> Result<Option<RemoteFile>> {
        let path = self.files_path("/info", [("path", Some(path.to_string()))]);
        match self.client.read(Call::new(Method::Get, path)) {
            Ok(json) => Ok(Some(parse_file(&json)?)),
            Err(Error::NotFound) => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub fn changes(&self, since: Option<EventId>, limit: usize) -> Result<ChangePage> {
        let path = with_query(
            &self.path("/changes"),
            [
                ("since", since.map(|event| event.to_string())),
                ("limit", Some(limit.to_string())),
            ],
        );
        Ok(parse_changes(
            &self.client.read(Call::new(Method::Get, path))?,
        )?)
    }

    /// Tells the server which events this device has, so it can drop older ones.
    pub fn report_cursor(&self, last: EventId) -> Result<()> {
        #[derive(Serialize)]
        struct Body {
            last_event_id: u64,
        }
        self.client.run(
            Call::new(Method::Put, self.path("/cursor"))
                .repeatable()
                .json(&Body {
                    last_event_id: last.0,
                }),
        )
    }

    /// Downloads the current version, or an older one that the server still has.
    pub fn download(&self, path: &SyncPath, version: Option<u64>) -> Result<Content> {
        let url = self.files_path(
            "",
            [
                ("path", Some(path.to_string())),
                ("version", version.map(|version| version.to_string())),
            ],
        );
        let call = Call::new(Method::Get, url).timeout(TRANSFER_TIMEOUT);
        let response = self.client.send(&call)?;
        let version = match response.header("X-File-Version") {
            Some(text) => text.parse().ok(),
            None => version,
        };
        let version = version.ok_or(WireError::EventId)?;
        let sealed = read_up_to(response.body, MAX_FILE)?;
        Ok(Content::new(self.key.open(&sealed)?, version))
    }

    /// Downloads the current versions of many files with one request. The server can answer for
    /// fewer files than were asked, or stop in the middle, and what arrived before is still good.
    pub fn download_many(
        &self,
        paths: &[SyncPath],
        mut on_file: impl FnMut(SyncPath, Result<Content>),
    ) -> Result<()> {
        let body = BatchRequest::new(paths.iter().map(|path| (path, None)));
        let call = Call::new(Method::Post, self.path("/files/batch"))
            .timeout(TRANSFER_TIMEOUT)
            .json(&body);
        let mut response = self.client.send(&call)?.body;
        let mut decoder = BatchDecoder::new(usize::try_from(MAX_FILE).unwrap_or(usize::MAX));
        let mut chunk = vec![0; CHUNK];
        loop {
            let read = response
                .read(&mut chunk)
                .map_err(|error| TransportError::Failed(error.to_string()))?;
            if read == 0 {
                return Ok(decoder.finish()?);
            }
            let mut input = &chunk[..read];
            while let Some(frame) = decoder.decode(&mut input)? {
                let content = match frame.status {
                    BatchStatus::Ok => self
                        .key
                        .open(&frame.body)
                        .map(|bytes| Content::new(bytes, frame.version))
                        .map_err(Error::from),
                    BatchStatus::NotFound => Err(Error::NotFound),
                    BatchStatus::Forbidden | BatchStatus::Error => {
                        Err(Error::Unavailable { status: 500 })
                    }
                };
                on_file(frame.path, content);
            }
        }
    }

    /// Uploads a new version. With `base` the server refuses it when its own version is another
    /// one. `Some(0)` stands for a file that must not exist yet.
    pub fn upload(
        &self,
        path: &SyncPath,
        content: &[u8],
        base: Option<u64>,
    ) -> Result<WriteResult> {
        let sealed = Zeroizing::new(self.key.seal(content)?);
        let mut call = Call::new(Method::Post, self.path("/files"))
            .timeout(TRANSFER_TIMEOUT)
            .header("X-File-Path", segment(path.as_str()))
            .header("X-File-Path-Encoding", "uri")
            .header("X-Local-Hash", ContentHash::of(content).to_string())
            .header("Content-Type", "application/octet-stream");
        if let Some(base) = base {
            call = call.header("X-Base-Version", base.to_string());
        }
        call.body = Some(sealed);
        Ok(parse_write_result(&self.client.read(call)?)?)
    }

    /// Does nothing when the file is already gone.
    pub fn delete(&self, path: &SyncPath, base: Option<u64>) -> Result<()> {
        let url = self.files_path("", [("path", Some(path.to_string()))]);
        let mut call = Call::new(Method::Delete, url);
        if let Some(base) = base {
            call = call.header("X-Base-Version", base.to_string());
        }
        match self.client.run(call) {
            Err(Error::NotFound) => Ok(()),
            done => done,
        }
    }

    /// Moves a file. With `base` the server refuses it when its own version is another one.
    pub fn rename(&self, from: &SyncPath, to: &SyncPath, base: Option<u64>) -> Result<WriteResult> {
        #[derive(Serialize)]
        struct Body<'a> {
            old_path: &'a str,
            new_path: &'a str,
            #[serde(skip_serializing_if = "Option::is_none")]
            base_version: Option<u64>,
        }
        let call = Call::new(Method::Post, self.path("/files/rename")).json(&Body {
            old_path: from.as_str(),
            new_path: to.as_str(),
            base_version: base,
        });
        Ok(parse_write_result(&self.client.read(call)?)?)
    }

    /// Brings a deleted file back on the server.
    pub fn restore(&self, path: &SyncPath) -> Result<()> {
        #[derive(Serialize)]
        struct Body {}
        let url = self.files_path("/restore", [("path", Some(path.to_string()))]);
        self.client.run(Call::new(Method::Post, url).json(&Body {}))
    }

    pub fn history(&self, path: &SyncPath) -> Result<Vec<FileVersion>> {
        let url = self.files_path("/history", [("path", Some(path.to_string()))]);
        Ok(parse_history(
            &self.client.read(Call::new(Method::Get, url))?,
        )?)
    }

    /// What [`Self::clean_history`] would free. Only the owner of the vault may ask.
    pub fn history_usage(&self) -> Result<HistoryUsage> {
        let call = Call::new(Method::Get, self.path("/history/usage"));
        Ok(HistoryUsage::parse(&self.client.read(call)?)?)
    }

    /// Removes the content of old versions and of deleted files for good, one part at a time.
    /// `before` is the moment of the [`HistoryUsage`] that the person saw.
    pub fn clean_history(&self, before: &str) -> Result<Cleaned> {
        #[derive(Serialize)]
        struct Body<'a> {
            before: &'a str,
        }
        let call = Call::new(Method::Post, self.path("/history/purge")).json(&Body { before });
        Ok(Cleaned::parse(&self.client.read(call)?)?)
    }

    /// Listens for changes as they happen. The stream ends after a few minutes, and whoever listens
    /// opens a new one.
    pub fn events(&self, last: Option<EventId>) -> Result<EventStream> {
        let mut call = Call::new(Method::Get, self.path("/events"))
            .timeout(EVENTS_TIMEOUT)
            .header("Accept", "text/event-stream");
        call.is_repeatable = false;
        if let Some(last) = last {
            call = call.header("Last-Event-ID", last.to_string());
        }
        Ok(EventStream::new(self.client.send(&call)?.body))
    }

    pub(crate) fn path(&self, rest: &str) -> String {
        format!("/sync/v1/vaults/{}{rest}", segment(self.vault.as_str()))
    }

    fn files_path<const N: usize>(
        &self,
        rest: &str,
        parameters: [(&str, Option<String>); N],
    ) -> String {
        with_query(&self.path(&format!("/files{rest}")), parameters)
    }
}
