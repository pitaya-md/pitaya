use markdown::Document;
use plugin_host::{FileMetadata, NoteReader, NoteSection};

pub struct Notes;

impl NoteReader for Notes {
    fn metadata(&self, text: &str) -> FileMetadata {
        plugin_notes::metadata(text)
    }

    fn sections(&self, text: &str) -> Vec<NoteSection> {
        let Ok(document) = Document::parse(text) else {
            return Vec::new();
        };
        plugin_notes::blocks(&document, text)
            .map(|block| {
                let (line_start, line_end) = block.lines();
                NoteSection {
                    html: block.html(),
                    line_start,
                    line_end,
                }
            })
            .collect()
    }
}
