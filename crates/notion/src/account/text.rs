//! Turns the rich text of the API into Markdown, or into the plain text of a property.

use language::tr;
use notion_client::Id;
use serde_json::Value;

use super::{address_of, page::Writer, values::days};
use crate::{Finding, column::words, source::is_notion_address};
use html_markdown::inline::{Line, Piece, Place, Style, code, formula, web_link};

/// The text without any formatting.
pub(super) fn plain(text: &Value) -> String {
    let pieces = text.as_array().into_iter().flatten();
    pieces.map(shown).collect()
}

fn shown(piece: &Value) -> &str {
    let text = piece["plain_text"].as_str();
    text.or_else(|| piece["text"]["content"].as_str())
        .unwrap_or_default()
}

/// What a piece of text leads to.
#[derive(PartialEq, Eq)]
enum Target<'v> {
    Notion(Id),
    Web(&'v str),
}

fn target(piece: &Value) -> Option<Target<'_>> {
    let mention = &piece["mention"];
    let kind = mention["type"].as_str().unwrap_or_default();
    if matches!(kind, "page" | "database" | "data_source") {
        let id = mention[kind]["id"].as_str().and_then(Id::parse);
        return id.map(Target::Notion);
    }
    let address = piece["href"]
        .as_str()
        .or_else(|| piece["text"]["link"]["url"].as_str())
        .or_else(|| mention["link_preview"]["url"].as_str())
        .or_else(|| mention["link_mention"]["href"].as_str())?;
    Some(match page_in(address) {
        Some(id) => Target::Notion(id),
        None => Target::Web(address),
    })
}

/// The page that an address of Notion is of.
pub(super) fn page_in(address: &str) -> Option<Id> {
    if !address.starts_with('/') && !is_notion_address(address) {
        return None;
    }
    let (address, _) = address.split_once('#').unwrap_or((address, ""));
    let (path, query) = address.split_once('?').unwrap_or((address, ""));
    // A page that is open on top of a database.
    let open = query
        .split('&')
        .find_map(|part| Id::parse(part.strip_prefix("p=")?));
    open.or_else(|| {
        let name: String = path.rsplit('/').next()?.replace('-', "");
        let start = name.len().checked_sub(32)?;
        Id::parse(name.get(start..)?)
    })
}

/// A whole address, because Notion writes those of its own pages without the first part.
fn whole(address: &str) -> String {
    match address.starts_with('/') {
        true => format!("https://app.notion.com{address}"),
        false => address.to_owned(),
    }
}

impl Writer<'_> {
    pub(super) fn line(&mut self, text: &Value) -> Line {
        let mut line = Line::default();
        let pieces = text.as_array().map_or(&[][..], Vec::as_slice);
        // A link whose text changes its form comes in parts.
        for pieces in pieces.chunk_by(|left, right| {
            let left = target(left);
            left.is_some() && left == target(right)
        }) {
            let Some(target) = pieces.first().and_then(target) else {
                for piece in pieces {
                    self.add_piece(piece, &mut line);
                }
                continue;
            };
            let link = match target {
                Target::Notion(id) => {
                    let label: String = pieces.iter().map(shown).collect();
                    let whole = pieces[0]["href"].as_str().map(whole);
                    self.link(&id, &label, whole)
                }
                Target::Web(address) => {
                    let mut label = Line::default();
                    for piece in pieces {
                        self.add_piece(piece, &mut label);
                    }
                    self.web(address, &label)
                }
            };
            line.push(Style::default(), Piece::Ready(link));
        }
        line
    }

    fn add_piece(&mut self, piece: &Value, line: &mut Line) {
        let form = &piece["annotations"];
        let is = |name: &str| form[name] == true;
        let color = form["color"].as_str().unwrap_or("default");
        let style = Style {
            underline: is("underline"),
            highlight: color.ends_with("_background"),
            strike: is("strikethrough"),
            strong: is("bold"),
            emphasis: is("italic"),
        };
        let text = shown(piece);
        if color != "default" && !style.highlight {
            let text: String = text.trim().chars().take(40).collect();
            self.findings.add(Finding::TextColor, text);
        }
        if let Some(latex) = piece["equation"]["expression"].as_str() {
            line.push(style, Piece::Ready(formula(latex)));
        } else if let Some((_, whole)) = days(&piece["mention"]["date"], None) {
            line.text(style, &whole);
        } else if is("code") {
            line.push(style, Piece::Ready(code(text)));
        } else {
            line.text(style, text);
        }
    }

    /// A link to a page or a database, or to Notion when it is not here.
    pub(super) fn link(&mut self, id: &Id, label: &str, address: Option<String>) -> String {
        // The address of a page says nothing here.
        let label = if label.contains("://") { "" } else { label };
        if let Some(note) = self.account.note_of(id) {
            return self.links.to(note, label);
        }
        let label = words(label);
        self.findings.add(
            Finding::LinkToNotion,
            match &*label {
                "" => self.name.to_owned(),
                label => tr!("{name} in {place}", name = label, place = self.name),
            },
        );
        let mut line = Line::default();
        line.text(Style::default(), &label);
        let address = address.unwrap_or_else(|| address_of(id));
        web_link(&line.markdown(Place::Line), &address)
    }

    pub(super) fn web(&mut self, address: &str, label: &Line) -> String {
        let text = label.markdown(Place::Line);
        let scheme = address.split_once(':').map(|(scheme, _)| scheme);
        match &*scheme.unwrap_or_default().to_ascii_lowercase() {
            "" | "javascript" | "data" | "vbscript" | "file" | "blob" => text,
            "mailto" | "tel" if address.split_once(':').is_some_and(|(_, to)| to == text) => text,
            _ => web_link(&text, address),
        }
    }

    /// Text that is not Markdown, with its links as they can be written there.
    pub(super) fn plain_line(&mut self, text: &Value) -> String {
        let mut line = String::new();
        for piece in text.as_array().into_iter().flatten() {
            let text = shown(piece);
            match target(piece) {
                Some(Target::Notion(id)) => match self.account.note_of(&id) {
                    Some(note) => line.push_str(&self.links.to(note, text)),
                    None => line.push_str(text),
                },
                Some(Target::Web(address)) if address != text => {
                    line.push_str(&format!("{text} ({address})"));
                }
                _ => match days(&piece["mention"]["date"], None) {
                    Some((_, whole)) => line.push_str(&whole),
                    None => line.push_str(text),
                },
            }
        }
        line.trim().to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_of_notion_says_its_page() {
        let id = "be633bf1dfa0436db259571129a590e5";
        let dashed = "be633bf1-dfa0-436d-b259-571129a590e5";
        for address in [
            format!("https://app.notion.com/p/Bug-bash-{id}"),
            format!("https://www.notion.so/me/{id}?pvs=4#{id}"),
            format!("/{dashed}"),
            format!("https://www.notion.so/{}?v=1&p={id}", "1".repeat(32)),
        ] {
            assert_eq!(page_in(&address).unwrap().as_str(), id, "{address}");
        }
        for address in [
            format!("https://example.com/{id}"),
            "https://www.notion.so/help".to_owned(),
            "/é".repeat(20),
        ] {
            assert_eq!(page_in(&address), None, "{address}");
        }
    }
}
