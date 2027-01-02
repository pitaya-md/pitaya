use css::ColorScheme;
use export::{Canceller, Page, Replacement, csv, html, plain_text, read_page};
use futures::executor::block_on;
use markdown::{Frontmatter, Value};
use notes_index::find_picture;
use plugin_looks::{callout_types, shown_texts};
use theme::Theme;
use vault::VaultPath;

use crate::{CoreError, OpenVault, error::failed, open_vault::parse};

fn value_text(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::List(values) => {
            let values: Vec<_> = values.iter().map(value_text).collect();
            values.join(", ")
        }
        value => value.to_text().into_owned(),
    }
}

/// `text` is that of the note, which the disk may not have yet.
#[uniffi::export]
impl OpenVault {
    /// A web page that needs no other file. The pictures and the diagrams of the note are in it.
    /// Drawing many diagrams can take half a minute.
    pub fn export_html(&self, path: &str, text: &str) -> Result<String, CoreError> {
        Ok(html(&self.page(path, text)?, &Canceller::default()))
    }

    /// The first table of a note, or its properties as one row when it has none.
    pub fn export_csv(&self, path: &str, text: &str) -> Result<String, CoreError> {
        let page = self.page(path, text)?;
        if let Some(table) = page.first_table() {
            let rows = std::iter::once(&table.header).chain(&table.rows);
            let rows = rows.map(|row| row.iter().map(|cell| plain_text(cell)).collect());
            return Ok(csv(&rows.collect::<Vec<_>>()));
        }
        let properties = Frontmatter::read(text);
        let properties = properties
            .iter()
            .flat_map(|found| found.properties().unwrap_or_default());
        let (mut header, mut row) = (vec!["title".to_owned()], vec![page.title]);
        for property in properties {
            header.push(property.key.clone());
            row.push(value_text(&property.value));
        }
        Ok(csv(&[header, row]))
    }
}

impl OpenVault {
    fn page(&self, path: &str, text: &str) -> Result<Page, CoreError> {
        let note: VaultPath = parse(path)?;
        let (title, _) = note.split_extension();
        let mut picture = |destination: &str| {
            let path = find_picture(&self.vault, &note, destination)?;
            self.vault.read_bytes(&path).ok().map(|file| file.bytes)
        };
        let added = block_on(shown_texts(self.plugins.text_writers(), text.into()));
        let added = added.into_iter().map(|(range, part)| Replacement {
            range,
            shown: part.into(),
        });
        let theme = Theme::builtin(ColorScheme::Light);
        let callouts = callout_types(&self.plugins.callouts(), theme);
        let added: Vec<_> = added.collect();
        read_page(title, text, &added, &callouts, &mut picture).map_err(failed)
    }
}
