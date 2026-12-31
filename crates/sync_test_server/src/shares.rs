use std::time::SystemTime;

use jiff::Timestamp;
use serde_json::{Value, json};
use sync::Access;
use sync_client::Method;

use crate::{
    Answer, Asked,
    files::can,
    state::{Share, State, Vault},
};

const PAGES: &str = "https://sync.invalid/s/";

pub(crate) fn seconds(at: SystemTime) -> Value {
    json!(Timestamp::try_from(at).ok().map(|at| at.to_string()))
}

impl Share {
    fn describe(&self) -> Value {
        json!({
            "id": self.id,
            "file_path": self.path,
            "created_by": self.created_by,
            "url": format!("{PAGES}{}", self.id),
            "wrapped_key": self.wrapped_key,
            "revision": self.revision,
            "size_bytes": self.page.len(),
            "expires_at": self.expires_at,
            "updated_at": seconds(self.updated_at),
        })
    }
}

impl Vault {
    pub fn move_share(&mut self, old: &str, new: &str) {
        for share in self.shares.iter_mut().filter(|share| share.path == old) {
            new.clone_into(&mut share.path);
        }
    }

    pub fn share_route(
        &mut self,
        asked: &Asked,
        rest: &[&str],
        (user, access): (&str, &Access),
        number: u64,
        now: SystemTime,
    ) -> Answer {
        if let (Method::Get, [""]) = (asked.method, rest) {
            let shares = self.shares.iter();
            let shares = shares.filter(|share| can(access, &share.path, Access::can_read));
            return Answer::json(&shares.map(Share::describe).collect());
        }
        let body = asked.body();
        if let (Method::Post, [""]) = (asked.method, rest) {
            return self.create_share(&body, (user, access), number, now);
        }
        let [id, rest @ ..] = rest else {
            return Answer::error(404, "not_found");
        };
        let Some(index) = self.shares.iter().position(|share| share.id == *id) else {
            return Answer::error(404, "not_found");
        };
        let share = &mut self.shares[index];
        if !can(access, &share.path, Access::can_write) {
            return Answer::error(403, "insufficient_role");
        }
        match (asked.method, rest) {
            (Method::Put, ["content"]) if !self.allows_public_links => {
                Answer::error(403, "public_links_disabled")
            }
            (Method::Put, ["content"]) => {
                share.page = asked.request.body.as_deref().cloned().unwrap_or_default();
                share.revision += 1;
                share.updated_at = now;
                Answer::json(&share.describe())
            }
            (Method::Patch, []) => {
                share.expires_at = body["expires_at"].clone();
                Answer::json(&share.describe())
            }
            (Method::Delete, []) => {
                self.shares.remove(index);
                Answer::done()
            }
            _ => Answer::error(404, "not_found"),
        }
    }

    fn create_share(
        &mut self,
        body: &Value,
        (user, access): (&str, &Access),
        number: u64,
        now: SystemTime,
    ) -> Answer {
        let path = body["file_path"].as_str().unwrap_or_default();
        if !can(access, path, Access::can_write) {
            return Answer::error(403, "insufficient_role");
        }
        if !self.allows_public_links {
            return Answer::error(403, "public_links_disabled");
        }
        if self.live(path).is_none() {
            return Answer::error(404, "not_found");
        }
        if let Some(share) = self.shares.iter().find(|share| share.path == path) {
            return Answer::json(&share.describe());
        }
        let share = Share {
            id: format!("share-{number}"),
            path: path.to_owned(),
            created_by: user.to_owned(),
            wrapped_key: body["wrapped_key"].as_str().unwrap_or_default().to_owned(),
            revision: 0,
            page: Vec::new(),
            expires_at: body["expires_at"].clone(),
            updated_at: now,
        };
        let answer = Answer::json(&share.describe());
        self.shares.push(share);
        answer
    }
}

impl State {
    pub fn set_share_key(&mut self, id: &str, wrapped_key: &str) {
        let shares = self.vaults.values_mut().flat_map(|vault| &mut vault.shares);
        for share in shares.filter(|share| share.id == id) {
            wrapped_key.clone_into(&mut share.wrapped_key);
        }
    }

    pub fn page(&self, url: &str) -> Option<Vec<u8>> {
        self.page_of(url.strip_prefix(PAGES)?)
    }

    pub fn page_of(&self, id: &str) -> Option<Vec<u8>> {
        let mut shares = self.vaults.values().flat_map(|vault| &vault.shares);
        let share = shares.find(|share| share.id == id && share.revision > 0)?;
        Some(share.page.clone())
    }
}
