//! Notion in memory. Its answers have the shape of the examples in the reference of its API.

use std::{
    collections::{HashMap, HashSet},
    io::Cursor,
    sync::Arc,
};

use notion_client::{Answer, Id, Progress, Request, Web};
use parking_lot::Mutex;
use serde_json::{Value, json};

/// Fewer than Notion gives, so that lists have more than one page.
const PAGE_SIZE: usize = 2;

pub fn id(number: u32) -> Id {
    Id::parse(&format!("59833787-2cf9-4fdf-8782-{number:012x}")).unwrap()
}

pub fn text(text: &str) -> Value {
    json!({
        "rich_text": [{"type": "text", "text": {"content": text, "link": null}, "plain_text": text}],
        "color": "default",
    })
}

pub fn block(number: u32, kind: &str, value: Value) -> Value {
    json!({
        "object": "block", "id": id(number), "type": kind, "has_children": false, "in_trash": false,
        kind: value,
    })
}

pub fn page(number: u32, title: &str) -> Value {
    json!({
        "object": "page", "id": id(number), "in_trash": false,
        "created_time": format!("2022-03-01T19:05:00.{number:03}Z"),
        "last_edited_time": "2022-07-06T20:25:00.000Z",
        "cover": null, "icon": {"type": "emoji", "emoji": "🥬"},
        "parent": {"type": "workspace", "workspace": true},
        "properties": {
            "Name": {"id": "title", "type": "title", "title": [{"type": "text", "plain_text": title}]},
        },
    })
}

pub fn row(number: u32, source: u32) -> Value {
    let mut page = page(number, &format!("Row {number}"));
    page["parent"] = json!({"type": "data_source_id", "data_source_id": id(source)});
    page
}

#[derive(Default)]
pub struct Notion {
    pub answers: Mutex<HashMap<String, (u16, Value)>>,
    lists: Mutex<HashMap<String, Vec<Value>>>,
    pub files: Mutex<HashMap<String, Result<Vec<u8>, String>>>,
    /// Addresses that break the connection. An empty one breaks all.
    pub broken: Mutex<HashSet<String>>,
    /// The connection of each key.
    pub keys: Mutex<HashMap<String, Id>>,
    /// What the next requests get instead of an answer.
    pub busy: Mutex<Vec<(u16, Option<u64>)>>,
    /// Stops the download when this path is asked for.
    pub stop_at: Mutex<Option<(String, Arc<Progress>)>>,
    /// How many rows one query gives.
    pub most_rows: Mutex<Option<(String, usize)>>,
    asked: Mutex<Vec<(String, String, Option<String>)>>,
    /// Requests as debug output shows them.
    pub printed: Mutex<Vec<String>>,
}

impl Notion {
    pub fn new(key: &str) -> Arc<Self> {
        let notion = Self::default();
        notion.keys.lock().insert(key.to_owned(), id(900));
        Arc::new(notion)
    }

    pub fn answer(&self, path: &str, answer: Value) {
        self.answers.lock().insert(path.to_owned(), (200, answer));
    }

    pub fn refuse(&self, path: &str, status: u16, code: &str) {
        let error = json!({"object": "error", "status": status, "code": code, "message": code});
        self.answers.lock().insert(path.to_owned(), (status, error));
    }

    pub fn list(&self, path: &str, items: Vec<Value>) {
        self.lists.lock().insert(path.to_owned(), items);
    }

    pub fn file(&self, address: &str, bytes: &[u8]) {
        let mut files = self.files.lock();
        files.insert(address.to_owned(), Ok(bytes.to_owned()));
    }

    pub fn redirect(&self, address: &str, target: &str) {
        let mut files = self.files.lock();
        files.insert(address.to_owned(), Err(target.to_owned()));
    }

    /// The host, the address and the key of every request.
    pub fn asked(&self) -> Vec<(String, String, Option<String>)> {
        self.asked.lock().clone()
    }

    pub fn forget(&self) {
        self.asked.lock().clear();
    }

    fn api(&self, request: &Request) -> (u16, Value) {
        let key = request.key().unwrap().expose();
        let Some(bot) = self.keys.lock().get(key).cloned() else {
            return (
                401,
                json!({"code": "unauthorized", "message": "API token is invalid."}),
            );
        };
        let path = request.url().path().strip_prefix("/v1/").unwrap();
        if path == "users/me" {
            let bot_of = json!({"owner": {"type": "workspace", "workspace": true},
                "workspace_id": "17ab3186-873d-418f-b899-c3f6a43f68de", "workspace_name": "Ada"});
            return (
                200,
                json!({"object": "user", "id": bot, "type": "bot", "bot": bot_of}),
            );
        }
        if let Some((stop, progress)) = &*self.stop_at.lock()
            && stop == path
        {
            progress.stop();
        }
        if let Some((status, answer)) = self.answers.lock().get(path) {
            return (*status, answer.clone());
        }
        let lists = self.lists.lock();
        let Some(items) = lists.get(path) else {
            return (
                404,
                json!({"code": "object_not_found", "message": "Could not find it."}),
            );
        };
        let body: Value = request
            .body()
            .map_or(Value::Null, |body| serde_json::from_str(body).unwrap());
        let cursor = request
            .url()
            .query_pairs()
            .find(|(name, _)| name == "start_cursor");
        let cursor = cursor.map(|(_, value)| value.into_owned());
        let cursor = cursor.or_else(|| body["start_cursor"].as_str().map(str::to_owned));
        let start = cursor.map_or(0, |cursor| {
            cursor.strip_prefix("a+b/").unwrap().parse().unwrap()
        });
        let since = body["filter"]["created_time"]["on_or_after"].as_str();
        let is_in = |item: &&Value| {
            since.is_none_or(|since| item["created_time"].as_str().unwrap() >= since)
        };
        let mut items: Vec<_> = items.iter().filter(is_in).collect();
        let most = self.most_rows.lock();
        let most = most
            .as_ref()
            .filter(|(list, _)| list == path)
            .map(|(_, most)| *most);
        let is_cut = most.is_some_and(|most| items.len() > most);
        items.truncate(most.unwrap_or(usize::MAX));
        let end = (start + PAGE_SIZE).min(items.len());
        let has_more = end < items.len();
        let mut answer = json!({
            "object": "list", "results": items[start..end], "has_more": has_more,
            "next_cursor": has_more.then(|| format!("a+b/{end}")),
        });
        if is_cut {
            answer["request_status"] =
                json!({"type": "incomplete", "incomplete_reason": "query_result_limit_reached"});
        }
        (200, answer)
    }
}

impl Web for Notion {
    fn send(&self, request: &Request) -> Result<Answer, String> {
        let host = request.url().host_str().unwrap().to_owned();
        let key = request.key().map(|key| key.expose().to_owned());
        let address = request.url().to_string();
        self.printed.lock().push(format!("{request:?}"));
        self.asked.lock().push((host.clone(), address.clone(), key));
        let broken = self.broken.lock();
        if broken.contains(&address) || broken.contains("") {
            return Err("the connection broke".to_owned());
        }
        drop(broken);
        let mut answer = Answer {
            status: 200,
            retry_after: None,
            location: None,
            body: Box::new(std::io::empty()),
        };
        if host != "api.notion.com" {
            match self.files.lock().get(&address) {
                Some(Ok(bytes)) => answer.body = Box::new(Cursor::new(bytes.clone())),
                Some(Err(target)) => {
                    answer.status = 302;
                    answer.location = Some(target.clone());
                }
                None => answer.status = 403,
            }
            return Ok(answer);
        }
        let busy = self.busy.lock().pop();
        if let Some((status, wait)) = busy {
            answer.status = status;
            answer.retry_after = wait;
            return Ok(answer);
        }
        let (status, value) = self.api(request);
        answer.status = status;
        answer.body = Box::new(Cursor::new(serde_json::to_vec(&value).unwrap()));
        Ok(answer)
    }
}
