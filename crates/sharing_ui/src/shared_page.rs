use anyhow::Result;
use base64ct::{Base64, Encoding};
use export::{Canceller, PictureFormat, fragment, plain_markdown, read_page};
use markdown::Document;
use notes_index::find_picture;
use plugin_ui::Exported;
use rustc_hash::FxHashMap;
use serde::{Deserialize, Serialize};
use sync::SyncRules;
use vault::{Vault, VaultPath};

/// All pictures of one page together. The others show as their names.
const MAX_PICTURES: usize = 20 * 1024 * 1024;

/// The page that the server puts around a note has no looks for these parts of a note.
const STYLES: &str = include_str!("shared_page.css");

/// A note as the page of a public link reads it, and other apps that open the link.
#[derive(Serialize)]
struct SharedPage {
    v: u8,
    title: String,
    /// What the page shows, for the words that the server's page counts and for the phone app.
    markdown: String,
    /// It refers to a picture as `pitaya-attachment:` and the index.
    html: String,
    attachments: Vec<Attachment>,
    author: Option<String>,
    tags: Vec<String>,
}

#[derive(Serialize)]
struct Attachment {
    /// As the Markdown names it. The path in the vault stays private.
    path: String,
    #[serde(rename = "type")]
    media_type: &'static str,
    data: String,
}

/// Who published a page, as the page says it.
pub(crate) fn author_of(page: &[u8]) -> Option<String> {
    #[derive(Deserialize)]
    struct Page {
        author: Option<String>,
    }
    serde_json::from_slice::<Page>(page).ok()?.author
}

/// Gives the page of a note as JSON. Pictures that stay out of sync stay out of it too.
pub(crate) fn shared_page(
    vault: &Vault,
    note: &VaultPath,
    text: &str,
    exported: &Exported,
    author: Option<String>,
    rules: &SyncRules,
) -> Result<Vec<u8>> {
    let (title, _) = note.split_extension();
    let mut attachments = Vec::new();
    let mut pictures = FxHashMap::default();
    let mut left = MAX_PICTURES;
    let mut picture = |destination: &str| {
        let known = pictures.entry(destination.to_owned()).or_insert_with(|| {
            let path = find_picture(vault, note, destination)?;
            if rules.excludes_path(path.as_str()) {
                return None;
            }
            let bytes = vault.read_bytes(&path).ok()?.bytes;
            let format = PictureFormat::of(&bytes)?;
            left = left.checked_sub(bytes.len())?;
            attachments.push(Attachment {
                path: format!("picture-{}", attachments.len() + 1),
                media_type: format.media_type(),
                data: Base64::encode_string(&bytes),
            });
            Some(bytes)
        });
        known.clone()
    };
    let page = read_page(
        title,
        text,
        &exported.replacements,
        &exported.callouts,
        &mut picture,
    )?;
    // The server shows the page in a frame with an address of its own, and its links open windows.
    let mut html = fragment(&page, &Canceller::default())
        .replace("<a href=\"#", "<a target=\"_self\" href=\"about:srcdoc#");
    for (index, attachment) in attachments.iter().enumerate() {
        let source = format!("data:{};base64,{}", attachment.media_type, attachment.data);
        html = html.replace(
            &format!("src=\"{source}\""),
            &format!("src=\"pitaya-attachment:{index}\""),
        );
    }
    // Last, because the page takes away the space above the first element.
    html.push_str(&format!("<style>{STYLES}</style>"));
    let markdown = plain_markdown(&page, &mut |picture| {
        let data = Base64::encode_string(&picture.bytes);
        let known = attachments.iter().find(|known| known.data == data);
        known.map_or_else(
            || format!("data:{};base64,{data}", picture.format.media_type()),
            |known| known.path.clone(),
        )
    });
    let page = SharedPage {
        v: 1,
        title: title.to_owned(),
        markdown,
        html,
        attachments,
        author,
        tags: Document::parse(text)?.tag_names(text),
    };
    Ok(serde_json::to_vec(&page)?)
}
