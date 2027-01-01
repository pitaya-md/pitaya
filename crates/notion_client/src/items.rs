use serde_json::{Map, Value};

use crate::{Client, Id, Progress, Result};

/// A page or a database that a key reaches, for the person to choose from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub id: Id,
    pub kind: ItemKind,
    pub title: String,
    pub parent: Parent,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ItemKind {
    Page,
    /// What Notion calls a data source. `database` is the block that shows it, which can show more
    /// than one.
    Database {
        database: Id,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Parent {
    Workspace,
    Page(Id),
    /// The page is a row of this [`ItemKind::Database`], by its `id`.
    Database(Id),
    /// Inside of a block, which does not say of which page.
    Block(Id),
    Unknown,
}

impl Parent {
    fn read(parent: &Value) -> Self {
        let id = |key: &str| Id::parse(parent[key].as_str()?);
        let kind = parent["type"].as_str().unwrap_or_default();
        let parent = match kind {
            "workspace" => Some(Self::Workspace),
            "page_id" => id(kind).map(Self::Page),
            "data_source_id" => id(kind).map(Self::Database),
            "block_id" => id(kind).map(Self::Block),
            _ => None,
        };
        parent.unwrap_or(Self::Unknown)
    }
}

impl Item {
    fn read(object: &Value) -> Option<Self> {
        if object["in_trash"] == true {
            return None;
        }
        let id = Id::of(object)?;
        Some(match object["object"].as_str()? {
            "page" => {
                let properties = object["properties"].as_object()?;
                let title = properties.values().find(|value| value["type"] == "title");
                Self {
                    id,
                    kind: ItemKind::Page,
                    title: title.map_or(String::new(), |title| plain(&title["title"])),
                    parent: Parent::read(&object["parent"]),
                }
            }
            "data_source" => {
                let database = Id::parse(object["parent"]["database_id"].as_str()?)?;
                Self {
                    id,
                    kind: ItemKind::Database { database },
                    title: plain(&object["title"]),
                    parent: Parent::read(&object["database_parent"]),
                }
            }
            _ => return None,
        })
    }
}

fn plain(text: &Value) -> String {
    let parts = text.as_array().into_iter().flatten();
    let text: String = parts
        .filter_map(|part| part["plain_text"].as_str())
        .collect();
    text.trim().to_owned()
}

impl Client {
    /// What the key reaches. Notion does not promise that it is all, so a download also follows the
    /// pages inside of those that it reads.
    pub fn items(&self, progress: &Progress) -> Result<Vec<Item>> {
        let mut items: Vec<Item> = Vec::new();
        self.query("search", Map::new(), progress, |object| {
            items.extend(Item::read(&object));
            Ok(())
        })?;
        items.sort_by(|left, right| left.id.cmp(&right.id));
        items.dedup_by(|second, first| second.id == first.id);
        Ok(items)
    }
}
