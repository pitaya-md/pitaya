use std::{collections::BTreeSet, fs, path::Path};

use import::{
    Findings, Import, ImportError, LeftOutReason, Links, Target, Written, keep_times, tag_name,
};
use markdown::{PropertyChange, Value, patch_frontmatter};
use notes_index::IncomingLinks;

use crate::{
    Finding,
    block::is_of_the_app,
    inline::Writer,
    page::{Block, blocks},
    source::{Item, Source},
};

/// Writes every page of `source` into the vault, with the files that belong to them. What is there when
/// it stops before the end stays.
pub fn import(source: &Source, target: &Target) -> Result<Import, ImportError> {
    let plan = target.plan(&source.items)?;
    let write = |item: &Item, location: &Path| write(source, &plan.links, item, location);
    let (mut import, written) = target.bring(&plan, &source.items, &[], write)?;
    let mut findings = source.findings.clone();
    written.into_iter().for_each(|own| findings.merge(own));
    import.findings = findings.map(Finding::text);
    import.left_out.extend(source.left_out.iter().cloned());
    import.report("Logseq", "", target);
    Ok(import)
}

fn write(
    source: &Source,
    links: &IncomingLinks,
    item: &Item,
    target: &Path,
) -> Written<Findings<Finding>> {
    let unreadable = |error: String| Ok(Err(LeftOutReason::Unreadable(error)));
    if !item.is_page {
        if let Err(error) = fs::copy(&item.location, target) {
            return match fs::File::open(&item.location) {
                Err(error) => unreadable(error.to_string()),
                Ok(_) => Err(ImportError::write(target, error)),
            };
        }
        keep_times(&item.location, target);
        return Ok(Ok((Findings::default(), Vec::new())));
    }
    let text = match fs::read(&item.location) {
        Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
        Err(error) => return unreadable(error.to_string()),
    };
    let mut writer = Writer {
        source,
        links: Links { links },
        page: &item.key,
        findings: BTreeSet::new(),
    };
    let text = match writer.page_text(item, &text) {
        Ok(text) => text,
        Err(error) => return unreadable(error.to_string()),
    };
    let mut findings = Findings::default();
    for finding in writer.findings {
        findings.add(finding, item.title.clone());
    }
    fs::write(target, &text).map_err(|error| ImportError::write(target, error))?;
    keep_times(&item.location, target);
    let needs = links.attachments(&item.path, &text);
    Ok(Ok((findings, needs)))
}

impl Writer<'_> {
    fn page_text(&mut self, item: &Item, text: &str) -> Result<String, markdown::PatchError> {
        let text = text.trim_start_matches('\u{feff}').replace("\r\n", "\n");
        // A page can have properties as other apps write them too.
        let (head, body) = front(&text);
        let mut blocks = blocks(body);
        let mut changes = Vec::new();
        let first = blocks.iter_mut().find(|block| {
            !block.properties.is_empty() || block.lines.iter().any(|line| !line.trim().is_empty())
        });
        // Those of the first block are those of the page, when it has nothing else.
        if let Some(first) = first.filter(|block| {
            block.indent.is_none() || block.lines.iter().all(|line| line.trim().is_empty())
        }) {
            changes = self.properties(&std::mem::take(&mut first.properties));
            first.indent = None;
        }
        if item.has_other_name() {
            let title = Value::String(item.title.clone());
            let aliases = changes.iter_mut().find_map(|change| match change {
                PropertyChange::Set {
                    key,
                    value: Value::List(list),
                } if key == "aliases" => Some(list),
                _ => None,
            });
            match aliases {
                Some(aliases) => aliases.insert(0, title),
                None => changes.push(PropertyChange::Set {
                    key: "aliases".to_owned(),
                    value: Value::List(vec![title]),
                }),
            }
        }
        let mut page = String::new();
        for block in &blocks {
            self.add(block, &mut page);
        }
        let page = page.trim_matches('\n');
        let text = match (head, page.starts_with("---")) {
            ("", true) => format!("\n{page}"),
            _ => format!("{head}{page}"),
        };
        Ok(patch_frontmatter(&text, &changes)?.apply(&text))
    }

    fn add(&mut self, block: &Block<'_>, page: &mut String) {
        let text = self.block_text(block);
        let Some(indent) = block.indent else {
            if !text.trim().is_empty() {
                page.push_str(&text);
                page.push_str("\n\n");
            }
            return;
        };
        let is_numbered = block
            .properties
            .contains(&("logseq.order-list-type", "number"));
        let bullet = if is_numbered { "1. " } else { "- " };
        for (number, line) in text.split('\n').enumerate() {
            let start = match number {
                0 => bullet,
                _ => &"   "[..bullet.len()],
            };
            let line = format!("{indent}{start}{line}");
            page.push_str(line.trim_end());
            page.push('\n');
        }
    }

    fn properties(&mut self, properties: &[(&str, &str)]) -> Vec<PropertyChange> {
        let mut changes = Vec::new();
        for (name, value) in properties {
            let name = name.to_lowercase();
            let parts = || {
                value
                    .split(',')
                    .map(str::trim)
                    .filter(|part| !part.is_empty())
            };
            let (key, value) = match &*name {
                "title" | "filters" | "public" | "file" | "file-path" => continue,
                name if is_of_the_app(name) || value.is_empty() => continue,
                "tags" | "tag" => {
                    let tags = parts().map(|tag| {
                        let bare = bare(tag);
                        let name = tag_name(bare);
                        if name != bare {
                            self.findings.insert(Finding::Tag);
                        }
                        name
                    });
                    let tags = tags.filter(|tag| !tag.is_empty()).map(Value::String);
                    ("tags", Value::List(tags.collect()))
                }
                "alias" | "aliases" => {
                    let names = parts().map(|name| Value::String(bare(name).to_owned()));
                    ("aliases", Value::List(names.collect()))
                }
                name => {
                    let links: Vec<_> = parts().collect();
                    let is_list =
                        links.len() > 1 && links.iter().all(|link| link.starts_with("[["));
                    let value = match is_list {
                        true => Value::List(
                            links
                                .iter()
                                .map(|link| Value::String(self.line(link)))
                                .collect(),
                        ),
                        false => scalar(&self.line(value)),
                    };
                    (name, value)
                }
            };
            let key = key.to_owned();
            changes.push(PropertyChange::Set { key, value });
        }
        changes
    }
}

fn scalar(text: &str) -> Value {
    match text {
        "true" => Value::Bool(true),
        "false" => Value::Bool(false),
        text => match text.parse() {
            // A number with a zero before it, such as a phone, is not one.
            Ok(number) if text == format!("{number}") => Value::Integer(number),
            _ => Value::String(text.to_owned()),
        },
    }
}

/// The name in `[[name]]`, `#name` or `#[[name]]`.
fn bare(name: &str) -> &str {
    let name = name.strip_prefix('#').unwrap_or(name);
    let inner = name
        .strip_prefix("[[")
        .and_then(|name| name.strip_suffix("]]"));
    inner.unwrap_or(name).trim()
}

/// The properties that a page begins with between two lines of `---`, and the rest.
fn front(text: &str) -> (&str, &str) {
    let end = text
        .strip_prefix("---\n")
        .and_then(|rest| rest.find("\n---\n"));
    match end {
        Some(end) => text.split_at("---\n".len() + end + "\n---\n".len()),
        None => ("", text),
    }
}
