use serde_json::{Value, json};
use sync::{Access, SyncPath, VaultId};
use sync_client::Method;

use crate::{
    Answer, Asked, Faults,
    shares::seconds,
    state::{Caller, Event, File, Rules, State, Vault, Version},
};

fn described(path: &str, file: &File) -> Value {
    let current = file.versions.last();
    json!({
        "file_path": path,
        "version": file.version,
        "checksum": current.map(|version| &version.checksum),
        "size_bytes": current.map(|version| version.body.len()),
        "deleted": file.deleted,
        "last_device_id": current.map(|version| &version.device),
        "last_modified_by": current.map(|version| &version.user),
        "updated_at": current.map(|version| seconds(version.at)),
    })
}

fn written(file: &File) -> Answer {
    Answer::json(&json!({ "version": file.version }))
}

fn frame(header: &Value, body: &[u8]) -> Vec<u8> {
    let header = header.to_string();
    let mut frame = Vec::new();
    frame.extend_from_slice(
        &u32::try_from(header.len())
            .unwrap_or_default()
            .to_be_bytes(),
    );
    frame.extend_from_slice(header.as_bytes());
    frame.extend_from_slice(&(body.len() as u64).to_be_bytes());
    frame.extend_from_slice(body);
    frame
}

impl Vault {
    pub fn live(&self, path: &str) -> Option<&File> {
        self.files.get(path).filter(|file| !file.deleted)
    }

    fn record(
        &mut self,
        id: u64,
        kind: &'static str,
        path: &str,
        old_path: Option<&str>,
        caller: &Caller,
    ) {
        self.events.push(Event {
            id,
            kind,
            path: path.to_owned(),
            old_path: old_path.map(str::to_owned),
            version: self.files.get(path).map_or(0, |file| file.version),
            user: caller.user_id.clone(),
            device: caller.device.clone(),
        });
    }

    fn latest_event(&self) -> u64 {
        self.events.last().map_or(0, |event| event.id)
    }
}

impl Event {
    fn describe(&self) -> Value {
        json!({
            "id": self.id,
            "event_type": self.kind,
            "file_path": self.path,
            "version": self.version,
            "actor_id": self.user,
            "device_id": self.device,
            "metadata": { "old_path": self.old_path },
        })
    }
}

pub(crate) fn can(access: &Access, path: &str, check: fn(&Access, &SyncPath) -> bool) -> bool {
    path.parse().is_ok_and(|path| check(access, &path))
}

impl State {
    pub fn drop_old_events(&mut self, vault: &VaultId) {
        if let Some(vault) = self.vaults.get_mut(vault.as_str()) {
            let dropped = vault.events.len().div_ceil(2);
            if let Some(last) = vault.events.drain(..dropped).next_back() {
                vault.oldest_cursor = last.id;
            }
        }
    }

    /// Removes every event and does not tell, as while a cleanup runs.
    pub fn lose_events(&mut self, vault: &VaultId) {
        if let Some(vault) = self.vaults.get_mut(vault.as_str()) {
            vault.events.clear();
        }
    }

    /// Loses the text of a file, but still lists it.
    pub fn lose_content(&mut self, vault: &VaultId, path: &str) {
        let vault = self.vaults.get_mut(vault.as_str());
        if let Some(file) = vault.and_then(|vault| vault.files.get_mut(path)) {
            for version in &mut file.versions {
                version.body.clear();
            }
        }
    }

    pub fn live_files(&self, vault: &VaultId) -> Vec<(String, Vec<u8>)> {
        let files = self.vaults.get(vault.as_str()).map(|vault| &vault.files);
        files
            .into_iter()
            .flatten()
            .filter(|(_, file)| !file.deleted)
            .filter_map(|(path, file)| Some((path.clone(), file.versions.last()?.body.clone())))
            .collect()
    }

    pub fn all_versions(&self, vault: &VaultId) -> Vec<(String, Vec<u8>)> {
        let files = self.vaults.get(vault.as_str()).map(|vault| &vault.files);
        files
            .into_iter()
            .flatten()
            .flat_map(|(path, file)| {
                let bodies = file.versions.iter().map(|version| version.body.clone());
                bodies.map(move |body| (path.clone(), body))
            })
            .collect()
    }

    pub fn sync_route(
        &mut self,
        asked: &Asked,
        id: &str,
        rest: &[&str],
        caller: &Caller,
    ) -> Answer {
        if self
            .accounts
            .get(&caller.email)
            .is_some_and(|account| account.is_unpaid)
        {
            return Answer::error(402, "subscription_expired");
        }
        let incoming = asked.request.body.as_deref().map_or(0, |body| body.len());
        if matches!((asked.method, rest), (Method::Post, ["files"])) && self.is_full(id, incoming) {
            return Answer::error(507, "quota_exceeded");
        }
        let event_id = self.number();
        let rules = self.rules.clone();
        let Some(vault) = self.vaults.get_mut(id) else {
            return Answer::error(403, "vault_access_denied");
        };
        let Some(member) = vault.members.get(&caller.email) else {
            return Answer::error(403, "vault_access_denied");
        };
        let access = member.access.clone();
        match (asked.method, rest) {
            (Method::Put, ["cursor"]) => Answer::done(),
            (Method::Get, ["changes"]) => changes(vault, asked, &access, &mut self.faults),
            (Method::Get, ["events"]) => events(vault, asked),
            (_, ["shares", rest @ ..]) => {
                let now = self.clock.now();
                vault.share_route(asked, rest, (&caller.user_id, &access), event_id, now)
            }
            (_, ["templates", rest @ ..]) => {
                let now = self.clock.now();
                vault.template_route(asked, rest, caller, event_id, now)
            }
            (_, ["history", rest @ ..]) => {
                if member.role != "owner" {
                    return Answer::error(403, "insufficient_role");
                }
                vault.history_route(asked, rest, caller.at)
            }
            (_, ["files", rest @ ..]) => {
                let before = vault.rules.clone();
                let answer = files(vault, asked, rest, &access, caller, event_id, &rules);
                if vault.rules != before {
                    self.update_access(id);
                }
                answer
            }
            _ => Answer::error(404, "not_found"),
        }
    }
}

fn changes(vault: &Vault, asked: &Asked, access: &Access, faults: &mut Faults) -> Answer {
    let number = |name| asked.query(name).and_then(|text| text.parse::<u64>().ok());
    let since = number("since").unwrap_or(0);
    if since < vault.oldest_cursor {
        return Answer::error(410, "cursor_expired");
    }
    let limit = number("limit").unwrap_or(100);
    let mut page: Vec<_> = vault
        .events
        .iter()
        .filter(|event| event.id > since)
        .filter(|event| {
            let mut paths = event.old_path.iter().chain([&event.path]);
            paths.any(|path| can(access, path, Access::can_read))
        })
        .take(usize::try_from(limit).unwrap_or(usize::MAX))
        .map(Event::describe)
        .collect();
    if faults.happens(|faults| faults.shuffle) && !page.is_empty() {
        for index in 0..page.len() {
            let other = faults.below(page.len());
            page.swap(index, other);
        }
        let repeated = page[faults.below(page.len())].clone();
        page.push(repeated);
    }
    Answer::json(&Value::from(page))
}

fn events(vault: &Vault, asked: &Asked) -> Answer {
    let last = asked
        .header("Last-Event-ID")
        .and_then(|text| text.parse::<u64>().ok())
        .unwrap_or(0);
    let mut stream = String::from(": connected\n\nevent: ping\ndata: {}\n\n");
    if last < vault.oldest_cursor {
        stream.push_str("event: reset\ndata: {}\n\n");
    }
    for event in vault.events.iter().filter(|event| event.id > last) {
        let data = event.describe();
        stream.push_str(&format!(
            "id: {}\nevent: {}\ndata: {data}\n\n",
            event.id, event.kind
        ));
    }
    Answer::bytes(stream.into_bytes())
}

fn files(
    vault: &mut Vault,
    asked: &Asked,
    rest: &[&str],
    access: &Access,
    caller: &Caller,
    event_id: u64,
    rules: &Rules,
) -> Answer {
    let path = asked.query("path").unwrap_or_default();
    let base = asked
        .header("X-Base-Version")
        .and_then(|text| text.parse::<u64>().ok());
    if !path.is_empty() && !can(access, path, Access::can_read) {
        return Answer::error(403, "forbidden");
    }
    match (asked.method, rest) {
        (Method::Get, ["list"]) => list(vault, asked, access),
        (Method::Get, ["info"]) => match vault.files.get(path) {
            Some(file) => Answer::json(&described(path, file)),
            None => Answer::error(404, "not_found"),
        },
        (Method::Get, ["history"]) => {
            let versions: Vec<_> = vault
                .files
                .get(path)
                .filter(|file| !file.is_moved)
                .into_iter()
                .flat_map(|file| file.versions.iter().rev())
                .map(|version| {
                    json!({
                        "snapshot_id": format!("snapshot-{}", version.number),
                        "version": version.number,
                        "checksum": version.checksum,
                        "size_bytes": version.body.len(),
                        "device_id": version.device,
                        "created_at": seconds(version.at),
                        "purged": version.is_purged,
                    })
                })
                .collect();
            Answer::json(&Value::from(versions))
        }
        (Method::Get, []) => {
            let wanted = asked
                .query("version")
                .and_then(|text| text.parse::<u64>().ok());
            let file = vault.files.get(path).filter(|file| !file.is_moved);
            let found = file.and_then(|file| match wanted {
                Some(wanted) => file.versions.iter().find(|known| known.number == wanted),
                None if file.deleted => None,
                None => file.versions.last(),
            });
            match found.filter(|version| !version.body.is_empty()) {
                Some(version) => {
                    Answer::bytes(version.body.clone()).header("X-File-Version", version.number)
                }
                None => Answer::error(404, "not_found"),
            }
        }
        (Method::Post, ["batch"]) if rules.has_batch => batch(vault, asked, access),
        (Method::Post, []) => upload(vault, asked, access, caller, base, event_id, rules),
        (Method::Delete, []) => {
            if !can(access, path, Access::can_write) {
                return Answer::error(403, "insufficient_role");
            }
            let Some(file) = vault.files.get_mut(path).filter(|file| !file.deleted) else {
                return Answer::error(404, "not_found");
            };
            if base.is_some_and(|base| base != file.version) {
                return Answer::error(409, "conflict");
            }
            file.deleted = true;
            file.version += 1;
            vault.shares.retain(|share| share.path != path);
            vault.rules.retain(|rule| rule.path != path);
            vault.record(event_id, "file_deleted", path, None, caller);
            Answer::done()
        }
        (Method::Post, ["restore"]) => match vault.files.get_mut(path) {
            Some(file) if file.deleted && !file.is_moved && !file.is_purged() => {
                file.deleted = false;
                file.version += 1;
                if let Some(mut version) = file.versions.last().cloned() {
                    version.number = file.version;
                    file.versions.push(version);
                }
                vault.record(event_id, "file_created", path, None, caller);
                Answer::done()
            }
            _ => Answer::error(404, "not_found"),
        },
        (Method::Post, ["rename"]) => rename(vault, asked, access, caller, event_id, rules),
        _ => Answer::error(404, "not_found"),
    }
}

fn list(vault: &Vault, asked: &Asked, access: &Access) -> Answer {
    const SMALL_PAGE: usize = 40;
    let start = asked
        .query("cursor")
        .and_then(|text| text.parse::<usize>().ok())
        .unwrap_or(0);
    let includes_deleted = asked.query("include_deleted") == Some("true");
    let visible: Vec<_> = vault
        .files
        .iter()
        .filter(|(path, file)| {
            (includes_deleted || !file.deleted) && can(access, path, Access::can_read)
        })
        .collect();
    let end = visible.len().min(start + SMALL_PAGE);
    let page: Vec<_> = visible[start.min(end)..end]
        .iter()
        .map(|(path, file)| described(path, file))
        .collect();
    let mut answer = Answer::json(&Value::from(page));
    if start == 0 {
        answer = answer.header("X-Latest-Event-ID", vault.latest_event());
    }
    if end < visible.len() {
        answer = answer.header("X-Next-Cursor", end);
    }
    answer
}

fn batch(vault: &Vault, asked: &Asked, access: &Access) -> Answer {
    let body = asked.body();
    let mut stream = Vec::new();
    for item in body["items"].as_array().into_iter().flatten() {
        let path = item["path"].as_str().unwrap_or_default();
        let header = |status: &str, version: u64| json!({ "path": path, "version": version, "status": status });
        let current = vault.live(path).and_then(|file| file.versions.last());
        let current = current.filter(|version| !version.body.is_empty());
        stream.extend(match current {
            _ if !can(access, path, Access::can_read) => frame(&header("forbidden", 0), &[]),
            Some(version) => frame(&header("ok", version.number), &version.body),
            None => frame(&header("not_found", 0), &[]),
        });
    }
    Answer::bytes(stream)
}

fn upload(
    vault: &mut Vault,
    asked: &Asked,
    access: &Access,
    caller: &Caller,
    base: Option<u64>,
    event_id: u64,
    rules: &Rules,
) -> Answer {
    let encoded = asked.header("X-File-Path").unwrap_or_default();
    let path = url::form_urlencoded::parse(encoded.replace('+', "%2B").as_bytes())
        .next()
        .map(|(path, _)| path.into_owned())
        .unwrap_or_default();
    let body = asked.request.body.as_deref().cloned().unwrap_or_default();
    if !can(access, &path, Access::can_write) {
        return Answer::error(403, "insufficient_role");
    }
    if body.len() as u64 > rules.max_upload_bytes {
        return Answer::error(413, "file_too_large");
    }
    let current = vault.files.get(&path).map_or(0, |file| file.version);
    if base.is_some_and(|base| base != current) {
        return Answer::error(409, "conflict");
    }
    let is_new = vault.live(&path).is_none();
    let file = vault.files.entry(path.clone()).or_insert(File {
        version: 0,
        deleted: false,
        is_moved: false,
        versions: Vec::new(),
    });
    if file.is_moved {
        file.is_moved = false;
        file.versions.clear();
    }
    file.version += 1;
    file.deleted = false;
    file.versions.push(Version {
        number: file.version,
        body,
        checksum: asked.header("X-Local-Hash").unwrap_or_default().to_owned(),
        device: caller.device.clone(),
        user: caller.user_id.clone(),
        at: caller.at,
        is_purged: false,
    });
    if file.versions.len() > 50 {
        file.versions.remove(0);
    }
    let answer = written(file);
    let kind = if is_new {
        "file_created"
    } else {
        "file_updated"
    };
    vault.record(event_id, kind, &path, None, caller);
    answer
}

fn rename(
    vault: &mut Vault,
    asked: &Asked,
    access: &Access,
    caller: &Caller,
    event_id: u64,
    rules: &Rules,
) -> Answer {
    let body = asked.body();
    let old = body["old_path"].as_str().unwrap_or_default();
    let new = body["new_path"].as_str().unwrap_or_default();
    if [old, new]
        .iter()
        .any(|path| !can(access, path, Access::can_write))
    {
        return Answer::error(403, "insufficient_role");
    }
    if vault.live(old).is_none() {
        return Answer::error(404, "not_found");
    }
    let base = body["base_version"].as_u64();
    let current = vault.live(old).map(|file| file.version);
    if base.is_some() && base != current {
        return Answer::error(409, "conflict");
    }
    if vault.live(new).is_some() {
        return Answer::error(409, "path_exists");
    }
    let Some(mut moved) = vault.files.shift_remove(old) else {
        return Answer::error(404, "not_found");
    };
    if rules.rename_leaves_tombstone {
        vault.files.insert(
            old.to_owned(),
            File {
                version: moved.version + 1,
                deleted: true,
                is_moved: rules.history_follows_rename,
                versions: moved.versions.clone(),
            },
        );
    }
    let previous = vault.files.get(new).map_or(0, |file| file.version);
    moved.version = moved.version.max(previous) + 1;
    if let Some(mut current) = moved.versions.last().cloned() {
        if !rules.history_follows_rename {
            moved.versions.clear();
        }
        current.number = moved.version;
        moved.versions.push(current);
    }
    let answer = written(&moved);
    vault.files.insert(new.to_owned(), moved);
    vault.carry_rules(old, new);
    vault.move_share(old, new);
    vault.record(event_id, "file_renamed", new, Some(old), caller);
    answer
}
