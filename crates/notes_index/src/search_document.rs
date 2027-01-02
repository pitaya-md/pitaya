use std::{ops::Range, sync::Arc};

use json_canvas::Says;
use vault::VaultPath;

use crate::index::is_canvas;

/// The text of a file as the full-text search sees it. Of a canvas, that is what its cards say.
pub struct SearchText {
    pub text: Arc<str>,
    /// Where each card is in the text, and in the file.
    cards: Vec<(Range<usize>, Range<usize>)>,
}

impl SearchText {
    /// Whether the search looks into this file.
    pub fn is_in(path: &VaultPath) -> bool {
        path.is_markdown() || is_canvas(path)
    }

    pub fn of(note: &vault::Note) -> Self {
        if !is_canvas(&note.path) {
            return Self {
                text: note.text.clone(),
                cards: Vec::new(),
            };
        }
        let (mut words, mut cards) = (String::new(), Vec::new());
        for card in json_canvas::cards(&note.text).unwrap_or_default() {
            let (Says::Text(said)
            | Says::Link(said)
            | Says::Group {
                label: Some(said), ..
            }) = card.says
            else {
                continue;
            };
            if !words.is_empty() {
                words.push_str("\n\n");
            }
            let start = words.len();
            words.push_str(&said.text);
            cards.push((start..words.len(), card.range));
        }
        Self {
            text: words.into(),
            cards,
        }
    }

    /// Where a part of the text is in the file. Of a canvas, that is the whole card.
    pub fn place_in_file(&self, range: Range<usize>) -> Range<usize> {
        let after = self
            .cards
            .partition_point(|(text, _)| text.start <= range.start);
        match after.checked_sub(1) {
            Some(place) => self.cards[place].1.clone(),
            None => range,
        }
    }
}

/// What the full-text search keeps of a note.
pub fn search_document(note: &vault::Note) -> search::Document {
    if is_canvas(&note.path) {
        return search::Document {
            id: note.path.as_str().to_owned(),
            title: note.path.split_extension().0.to_owned(),
            path: note.path.as_str().to_owned(),
            body: SearchText::of(note).text.to_string(),
            tags: Vec::new(),
            properties: Vec::new(),
            modified: note.stamp.modified,
        };
    }
    let parsed = markdown::Document::parse(&note.text);
    let parsed = parsed.inspect_err(|error| log::debug!("{}: {error}", note.path));
    let parsed = parsed.ok();
    let frontmatter = parsed.as_ref().and_then(markdown::Document::frontmatter);
    let properties = frontmatter.and_then(|frontmatter| frontmatter.properties().ok());
    search::Document {
        id: note.path.as_str().to_owned(),
        title: note.path.split_extension().0.to_owned(),
        path: note.path.as_str().to_owned(),
        body: note.text[frontmatter.map_or(0, |frontmatter| frontmatter.range().end)..].to_owned(),
        tags: parsed
            .as_ref()
            .map(|parsed| parsed.tag_names(&note.text))
            .unwrap_or_default(),
        properties: properties.into_iter().flatten().flat_map(texts).collect(),
        modified: note.stamp.modified,
    }
}

fn texts(property: &markdown::Property) -> Vec<(String, String)> {
    let values = match &property.value {
        markdown::Value::List(items) => items.as_slice(),
        value => std::slice::from_ref(value),
    };
    let texts = values.iter().map(|value| value.to_text().into_owned());
    texts.map(|text| (property.key.clone(), text)).collect()
}
