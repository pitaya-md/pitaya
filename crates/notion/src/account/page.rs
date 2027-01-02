//! Turns the blocks of a page into the Markdown of a note.

use import::{Findings, Fitted, Links};
use language::tr;
use markdown::PatchError;
use notion_client::{Block as Source, Id};
use serde_json::Value;

use super::{Account, id_of, text::plain};
use crate::{
    Finding,
    callout::callout,
    column::words,
    convert::{about, with_properties},
};
use html_markdown::{
    blocks::{Block, Kind, add_line, code_of, heading, item_of, join, math, quote, table_of},
    inline::{Line, Place, Style, encoded},
};

/// Writes one note.
pub(super) struct Writer<'a> {
    pub account: &'a Account,
    pub links: Links<'a>,
    /// What the findings call the note.
    pub name: &'a str,
    /// The page itself, which has its files.
    pub page: Option<Id>,
    pub findings: Findings<Finding>,
}

impl<'a> Writer<'a> {
    pub(super) fn new(account: &'a Account, links: Links<'a>, name: &'a str) -> Self {
        Self {
            account,
            links,
            name,
            page: None,
            findings: Findings::default(),
        }
    }

    pub(super) fn page(
        &mut self,
        page: &Value,
        title: &str,
        blocks: &[Source],
        row: Option<(usize, &[Fitted])>,
    ) -> Result<String, PatchError> {
        self.page = id_of(page);
        let mut content = Vec::new();
        self.add_cover(page, &mut content);
        content.extend(self.blocks(blocks));
        let mut text = join(&content, false);
        if !text.is_empty() {
            text.push('\n');
        }
        let mut changes = about(self.emoji(&page["icon"]), Some(title));
        if let Some((table, fitted)) = row {
            changes.extend(self.properties(page, table, fitted));
        }
        with_properties(text, &changes)
    }

    /// The note of a database, which has its settings.
    pub(super) fn database(
        &mut self,
        table: usize,
        fitted: &[Fitted],
    ) -> Result<String, PatchError> {
        let (source, database) = {
            let table = &self.account.tables[table];
            (&table.source, &table.database)
        };
        let mut content = Vec::new();
        self.add_cover(database, &mut content);
        for object in [database, source] {
            let line = self.line(&object["description"]);
            let before = content.len();
            add_line(&line, &mut content);
            // Most databases have one table, and then both say the same.
            if before > 0
                && content.len() > before
                && content[before].text == content[before - 1].text
            {
                content.pop();
            }
        }
        let mut text = join(&content, false);
        if !text.is_empty() {
            text.push('\n');
        }
        let icon = self.emoji(&database["icon"]);
        let icon = icon.or_else(|| self.emoji(&source["icon"]));
        let mut changes = about(icon, Some(&self.account.databases[table].name));
        let (settings, _) = self.account.settings(table, fitted);
        changes.push(settings.change());
        with_properties(text, &changes)
    }

    fn emoji<'v>(&mut self, icon: &'v Value) -> Option<&'v str> {
        let emoji = icon["emoji"].as_str();
        if emoji.is_none() && icon.is_object() {
            self.findings.add(Finding::Icon, self.name);
        }
        emoji
    }

    fn add_cover(&mut self, object: &Value, blocks: &mut Vec<Block>) {
        // One of the gallery of Notion is only decoration, and somewhere else on the web.
        if let Some(path) = self.account.file_of(id_of(object), "cover".to_owned()) {
            let cover = self.links.picture(path, None);
            blocks.push(Block::new(Kind::Paragraph, cover));
        }
    }

    fn blocks(&mut self, sources: &[Source]) -> Vec<Block> {
        let mut blocks = Vec::new();
        let mut number: u64 = 0;
        for source in sources {
            let kind = source.block["type"].as_str().unwrap_or_default();
            let value = &source.block[kind];
            if kind != "numbered_list_item" {
                number = 0;
                self.add_block(kind, value, source, &mut blocks);
                continue;
            }
            let start = value["list_start_index"].as_u64();
            number = start.unwrap_or(number + 1);
            let block = self.item(value, source, &format!("{number}. "));
            let kind = Kind::Item {
                is_numbered: true,
                is_first: number == 1,
            };
            blocks.push(Block { kind, ..block });
        }
        blocks
    }

    fn add_block(&mut self, kind: &str, value: &Value, source: &Source, blocks: &mut Vec<Block>) {
        match kind {
            "paragraph" | "template" => {
                add_line(&self.line(&value["rich_text"]), blocks);
                // Blocks below a paragraph are indented in Notion.
                blocks.extend(self.blocks(&source.children));
            }
            "heading_1" | "heading_2" | "heading_3" | "heading_4" => {
                let level = kind[8..].parse().unwrap_or(1);
                let title = self.line(&value["rich_text"]);
                blocks.extend(heading(level, &title));
                blocks.extend(self.blocks(&source.children));
            }
            "bulleted_list_item" | "toggle" => blocks.push(self.item(value, source, "- ")),
            "to_do" => {
                let marker = if value["checked"] == true {
                    "- [x] "
                } else {
                    "- [ ] "
                };
                blocks.push(self.item(value, source, marker));
            }
            "quote" => {
                let content = self.content(value, source);
                blocks.extend(quote(&content));
            }
            "callout" => {
                let content = self.content(value, source);
                let icon = value["icon"]["emoji"].as_str();
                blocks.push(callout(icon, &content));
            }
            "code" => {
                let language = value["language"].as_str().unwrap_or_default();
                let language = language.to_lowercase().replace(' ', "-");
                let language = if language == "plain-text" {
                    ""
                } else {
                    &language
                };
                blocks.push(code_of(&plain(&value["rich_text"]), language));
                add_line(&self.line(&value["caption"]), blocks);
            }
            "equation" => {
                blocks.push(math(value["expression"].as_str().unwrap_or_default()));
            }
            "divider" => blocks.push(Block::new(Kind::Other, "---".to_owned())),
            "table" => blocks.extend(self.table(source)),
            "image" | "video" | "audio" | "file" | "pdf" => {
                self.add_file(kind, value, source, blocks);
            }
            "bookmark" | "embed" | "link_preview" => self.add_address(value, blocks),
            "child_page" => {
                let title = value["title"].as_str().unwrap_or_default();
                let link = id_of(&source.block).map(|id| self.link(&id, title, None));
                blocks.extend(link.map(|link| Block::new(Kind::Paragraph, link)));
            }
            "child_database" => self.add_database(value, source, blocks),
            "link_to_page" => {
                let of = value["type"].as_str().unwrap_or_default();
                let id = value[of].as_str().and_then(Id::parse);
                let link = id.map(|id| self.link(&id, "", None));
                blocks.extend(link.map(|link| Block::new(Kind::Paragraph, link)));
            }
            "tab" => {
                for tab in &source.children {
                    self.add_titled(&tab.block["paragraph"]["rich_text"], tab, blocks);
                }
            }
            "meeting_notes" | "transcription" => self.add_titled(&value["title"], source, blocks),
            "column_list" | "column" | "synced_block" => {
                blocks.extend(self.blocks(&source.children));
            }
            // Pitaya has the headings of the open note in its sidebar, and its place above it.
            "table_of_contents" | "breadcrumb" => {}
            _ => {
                let before = blocks.len();
                for text in ["title", "rich_text", "caption"] {
                    match &value[text] {
                        Value::String(text) => {
                            let mut line = Line::default();
                            line.text(Style::default(), text);
                            add_line(&line, blocks);
                        }
                        text => add_line(&self.line(text), blocks),
                    }
                }
                blocks.extend(self.blocks(&source.children));
                if blocks.len() == before {
                    let kind = value["block_type"].as_str().unwrap_or(kind);
                    let example = tr!(
                        "{name} in {place}",
                        name = kind.replace('_', " "),
                        place = self.name
                    );
                    self.findings.add(Finding::Block, example);
                }
            }
        }
    }

    /// The text of a block and the blocks inside of it.
    fn content(&mut self, value: &Value, source: &Source) -> Vec<Block> {
        let mut content = Vec::new();
        add_line(&self.line(&value["rich_text"]), &mut content);
        content.extend(self.blocks(&source.children));
        content
    }

    fn item(&mut self, value: &Value, source: &Source, marker: &str) -> Block {
        let content = self.content(value, source);
        item_of(&content, marker)
    }

    fn add_titled(&mut self, title: &Value, source: &Source, blocks: &mut Vec<Block>) {
        let mut line = Line::default();
        let style = Style {
            strong: true,
            ..Style::default()
        };
        line.text(style, &words(&plain(title)));
        add_line(&line, blocks);
        blocks.extend(self.blocks(&source.children));
    }

    fn table(&mut self, source: &Source) -> Option<Block> {
        let rows = source.children.iter().map(|row| {
            let cells = row.block["table_row"]["cells"].as_array();
            let cells = cells.into_iter().flatten();
            cells
                .map(|cell| self.line(cell).markdown(Place::Cell))
                .collect()
        });
        table_of(rows.collect())
    }

    fn add_file(&mut self, kind: &str, value: &Value, source: &Source, blocks: &mut Vec<Block>) {
        let caption = self.line(&value["caption"]);
        let name = value["name"].as_str().unwrap_or_default();
        let text = if let Some(address) = value["external"]["url"].as_str() {
            let mut label = Line::default();
            label.text(Style::default(), name);
            match kind {
                "image" if address.starts_with("http") => format!("![]({})", encoded(address)),
                _ => self.web(address, &label),
            }
        } else {
            match self
                .account
                .file_of(id_of(&source.block), "file".to_owned())
            {
                Some(path) if kind == "image" => self.links.picture(path, None),
                Some(path) => self.links.to(path, ""),
                None => {
                    self.miss(if name.is_empty() { kind } else { name });
                    name.to_owned()
                }
            }
        };
        if !text.is_empty() {
            blocks.push(Block::new(Kind::Paragraph, text));
        }
        add_line(&caption, blocks);
    }

    fn add_address(&mut self, value: &Value, blocks: &mut Vec<Block>) {
        let address = value["url"].as_str().unwrap_or_default();
        let caption = self.line(&value["caption"]);
        // Notion signs the address of a file that it keeps, and then it only works for a while.
        if address.contains("X-Amz-Signature=") {
            self.miss(tr!("an embedded file").as_str());
            return add_line(&caption, blocks);
        }
        let text = self.web(address, &caption);
        if !text.is_empty() {
            blocks.push(Block::new(Kind::Paragraph, text));
        }
    }

    fn add_database(&mut self, value: &Value, source: &Source, blocks: &mut Vec<Block>) {
        let title = value["title"].as_str().unwrap_or_default();
        let Some(id) = id_of(&source.block) else {
            return;
        };
        let account = self.account;
        let tables = account.shown.get(&id).map_or(&[][..], Vec::as_slice);
        let notes: Vec<_> = tables
            .iter()
            .filter_map(|table| account.databases[*table].note.as_ref())
            .collect();
        if notes.is_empty() {
            let link = self.link(&id, title, None);
            return blocks.push(Block::new(Kind::Paragraph, link));
        }
        let title = if notes.len() == 1 { title } else { "" };
        for note in notes {
            blocks.push(Block::new(Kind::Paragraph, self.links.to(note, title)));
        }
    }

    pub(super) fn miss(&mut self, name: &str) {
        let example = tr!("{name} in {place}", place = self.name);
        self.findings.add(Finding::MissingFile, example);
    }
}
