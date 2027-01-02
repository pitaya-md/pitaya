use std::{
    io::{self, Read},
    sync::Arc,
    time::{Duration, Instant},
};

use language::{Text, tr};
use parking_lot::Mutex;
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use secrets::Secret;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use url::Url;

use crate::{Error, Id, Progress, Request, Result, Web, web::Answer};

/// Notion gives up on a page of answers long before.
const LARGEST_ANSWER: u64 = 64 << 20;
pub(crate) const ATTEMPTS: u32 = 6;
/// Notion never asks for more because of one connection, and a workspace that waits longer is busy.
const LONGEST_WAIT: u64 = 120;
const MOST_REDIRECTS: usize = 5;
const PAGE_SIZE: u32 = 100;

/// How fast to ask.
#[derive(Clone, Copy, Debug)]
pub struct Pace {
    /// From one request to the next.
    pub between: Duration,
    /// How long a second is when Notion asks to wait. Only tests change it.
    pub second: Duration,
}

impl Default for Pace {
    /// 180 requests in a minute, which every plan of Notion allows.
    fn default() -> Self {
        Self {
            between: Duration::from_millis(334),
            second: Duration::from_secs(1),
        }
    }
}

/// The connection that a key belongs to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    pub bot: Id,
    pub workspace: String,
    /// The name of the workspace.
    pub name: Option<String>,
}

impl Account {
    pub(crate) fn is_same(&self, other: &Self) -> bool {
        (&self.bot, &self.workspace) == (&other.bot, &other.workspace)
    }
}

/// Asks the API of Notion with one key, never faster than its limits. It only reads.
pub struct Client {
    web: Arc<dyn Web>,
    key: Secret,
    pace: Pace,
    /// When the next request may go.
    next: Mutex<Instant>,
}

impl Client {
    pub fn new(web: Arc<dyn Web>, key: &str, pace: Pace) -> Self {
        Self {
            web,
            key: Secret::new(key.trim().to_owned()),
            pace,
            next: Mutex::new(Instant::now()),
        }
    }

    pub(crate) fn key(&self) -> &Secret {
        &self.key
    }

    /// Who the key belongs to. This is also how to find out whether Notion accepts it.
    pub fn account(&self, progress: &Progress) -> Result<Account> {
        let user = self.get("users/me", progress)?;
        let bot = &user["bot"];
        let account = Id::of(&user).zip(bot["workspace_id"].as_str());
        let (id, workspace) = account.ok_or_else(|| unreadable(tr!("who the key belongs to")))?;
        Ok(Account {
            bot: id,
            workspace: workspace.to_owned(),
            name: bot["workspace_name"].as_str().map(str::to_owned),
        })
    }

    pub(crate) fn get(&self, path: &str, progress: &Progress) -> Result<Value> {
        self.ask(path, None, progress)
    }

    /// Goes through a list that is asked for with `GET`.
    pub(crate) fn list(
        &self,
        path: &str,
        progress: &Progress,
        mut each: impl FnMut(Value) -> Result<()>,
    ) -> Result<()> {
        let mut cursor: Option<String> = None;
        loop {
            let join = if path.contains('?') { '&' } else { '?' };
            let mut page = format!("{path}{join}page_size={PAGE_SIZE}");
            if let Some(cursor) = &cursor {
                let cursor = utf8_percent_encode(cursor, NON_ALPHANUMERIC);
                page.push_str(&format!("&start_cursor={cursor}"));
            }
            let mut answer = self.get(&page, progress)?;
            for item in taken(&mut answer)? {
                each(item)?;
            }
            cursor = match next_cursor(&answer, cursor.as_deref())? {
                Some(next) => Some(next),
                None => return Ok(()),
            };
        }
    }

    /// The same for a list that is asked for with `POST`. Says whether Notion gave all of it.
    pub(crate) fn query(
        &self,
        path: &str,
        mut body: Map<String, Value>,
        progress: &Progress,
        mut each: impl FnMut(Value) -> Result<()>,
    ) -> Result<bool> {
        body.insert("page_size".to_owned(), json!(PAGE_SIZE));
        let mut is_whole = true;
        loop {
            let mut answer = self.ask(path, Some(&body), progress)?;
            is_whole &= answer["request_status"]["type"] != "incomplete";
            for item in taken(&mut answer)? {
                each(item)?;
            }
            let cursor = body.get("start_cursor").and_then(Value::as_str);
            match next_cursor(&answer, cursor)? {
                Some(next) => body.insert("start_cursor".to_owned(), next.into()),
                None => return Ok(is_whole),
            };
        }
    }

    /// Every request only reads, so it can be repeated.
    fn ask(
        &self,
        path: &str,
        body: Option<&Map<String, Value>>,
        progress: &Progress,
    ) -> Result<Value> {
        let body = body.map(serde_json::to_string).transpose();
        let body = body.map_err(|error| Error::Unreadable(error.to_string()))?;
        // A key with anything else in it is not a key, and a header cannot have it.
        if !self
            .key
            .expose()
            .bytes()
            .all(|byte| byte.is_ascii_graphic())
        {
            return Err(Error::KeyRefused);
        }
        let request = Request::api(path, body, &self.key);
        let request = request.ok_or_else(|| unreadable(tr!("an id")))?;
        let mut attempt = 0;
        loop {
            attempt += 1;
            self.wait_for_turn(progress)?;
            let answer = self.web.send(&request).map_err(Error::Unreachable);
            let answer = answer.and_then(|answer| {
                let (status, wait) = (answer.status, answer.retry_after);
                match read(answer.body) {
                    Ok(bytes) => Ok((status, wait, bytes)),
                    Err(error) => Err(Error::Unreachable(error.to_string())),
                }
            });
            let (error, wait) = match answer {
                Ok((200, _, bytes)) => {
                    return serde_json::from_slice(&bytes)
                        .map_err(|error| Error::Unreadable(error.to_string()));
                }
                Ok((status, wait, bytes)) => {
                    let error: Value = serde_json::from_slice(&bytes).unwrap_or_default();
                    match status {
                        429 if error["code"] == "public_api_request_blocked" => {
                            return Err(refusal(status, &error));
                        }
                        429 | 500 | 502 | 503 | 504 | 529 => (Error::Busy, wait),
                        _ => return Err(refusal(status, &error)),
                    }
                }
                Err(error) => (error, None),
            };
            if attempt == ATTEMPTS || wait.is_some_and(|wait| wait > LONGEST_WAIT) {
                return Err(error);
            }
            let wait = wait.unwrap_or(0).max(1 << (attempt - 1));
            self.pause(self.pace.second.saturating_mul(wait as u32));
        }
    }

    fn wait_for_turn(&self, progress: &Progress) -> Result<()> {
        loop {
            let turn = *self.next.lock();
            progress.sleep_until(turn)?;
            let mut next = self.next.lock();
            let now = Instant::now();
            // Another thread can have taken the turn, or Notion can have asked to wait.
            if *next <= now {
                *next = now + self.pace.between;
                return Ok(());
            }
        }
    }

    /// Holds every thread back, because the limits are those of the connection.
    fn pause(&self, wait: Duration) {
        let mut next = self.next.lock();
        *next = (*next).max(Instant::now() + wait);
    }

    /// Waits before a file is asked for once more.
    pub(crate) fn rest(&self, attempt: u32, progress: &Progress) -> Result<()> {
        let wait = self.pace.second.saturating_mul(1 << (attempt - 1));
        progress.sleep_until(Instant::now() + wait)
    }

    /// Opens a file that Notion keeps. The key does not go with the request, wherever it leads.
    pub(crate) fn file(&self, address: &str, progress: &Progress) -> Result<Answer> {
        let invalid = || unreadable(tr!("the address of a file"));
        let mut url = Url::parse(address).map_err(|_| invalid())?;
        for _ in 0..=MOST_REDIRECTS {
            progress.check()?;
            if url.scheme() != "https" {
                return Err(invalid());
            }
            let answer = self.web.send(&Request::file(url.clone()));
            let answer = answer.map_err(Error::Unreachable)?;
            if !matches!(answer.status, 301 | 302 | 303 | 307 | 308) {
                return Ok(answer);
            }
            let location = answer.location.ok_or_else(invalid)?;
            url = url.join(&location).map_err(|_| invalid())?;
        }
        Err(invalid())
    }
}

fn refusal(status: u16, error: &Value) -> Error {
    match status {
        401 => Error::KeyRefused,
        403 => Error::MayNotRead,
        404 => Error::NotShared,
        status => Error::Notion {
            status,
            message: error["message"]
                .as_str()
                .unwrap_or(tr!("no reason").as_str())
                .to_owned(),
        },
    }
}

fn read(body: impl Read) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    body.take(LARGEST_ANSWER + 1).read_to_end(&mut bytes)?;
    match bytes.len() as u64 > LARGEST_ANSWER {
        true => Err(io::Error::other(tr!("the answer is too large").as_str())),
        false => Ok(bytes),
    }
}

fn taken(answer: &mut Value) -> Result<Vec<Value>> {
    match answer["results"].take() {
        Value::Array(items) => Ok(items),
        _ => Err(unreadable(tr!("a list"))),
    }
}

/// A cursor that repeats would never end.
fn next_cursor(answer: &Value, before: Option<&str>) -> Result<Option<String>> {
    if answer["has_more"] != true {
        return Ok(None);
    }
    match answer["next_cursor"].as_str() {
        Some(next) if Some(next) != before => Ok(Some(next.to_owned())),
        _ => Err(unreadable(tr!("the place in a list"))),
    }
}

pub(crate) fn unreadable(what: Text) -> Error {
    Error::Unreadable(what.into())
}
