use gpui::{AnyElement, App, FontWeight, IntoElement, ParentElement, SharedString, Styled, div};
use markdown::Frontmatter;
use ui::{Label, LabelSize, ThemeContext, Tone, rems_from_px};
use vault::{Vault, VaultPath};

use crate::note_view::title;

/// How much of a note is read for its preview, in bytes. More does not fit next to the rows.
const LONGEST: usize = 3_000;
const MOST_TAGS: usize = 8;

/// The start of a note, or what is around a place in it, without Markdown marks.
pub struct NotePreview {
    title: SharedString,
    tags: Vec<String>,
    paragraphs: Vec<SharedString>,
}

impl NotePreview {
    /// Starts at the line of `place`. Nothing when the note cannot be read.
    pub(crate) fn read(vault: &Vault, path: VaultPath, place: usize) -> Option<Self> {
        let note = vault.read(&path);
        let note = note.inspect_err(|error| log::debug!("a note has no preview: {error}"));
        let text = note.ok()?.text;
        let frontmatter = Frontmatter::read(&text);
        let body = frontmatter.as_ref().map_or(0, |found| found.range().end);
        let place = text.floor_char_boundary(place.max(body));
        let line = text[body..place]
            .rfind('\n')
            .map_or(body, |at| body + at + 1);
        let end = text.floor_char_boundary(line + LONGEST);
        let mut tags = frontmatter
            .map(|found| found.string_list("tags"))
            .unwrap_or_default();
        tags.truncate(MOST_TAGS);
        let title = SharedString::from(title(&path).to_owned());
        let mut paragraphs = paragraphs(&search::plain_text(&text[line..end]));
        if paragraphs.first() == Some(&title) {
            paragraphs.remove(0);
        }
        Some(Self {
            title,
            tags,
            paragraphs,
        })
    }

    pub fn paragraphs(&self) -> &[SharedString] {
        &self.paragraphs
    }

    pub(crate) fn render(&self, cx: &App) -> AnyElement {
        let theme = cx.theme();
        let tags = (!self.tags.is_empty()).then(|| {
            let tags: Vec<_> = self.tags.iter().map(|tag| format!("#{tag}")).collect();
            Label::new(tags.join(" "))
                .size(LabelSize::Small)
                .tone(Tone::Muted)
        });
        let paragraphs = self.paragraphs.iter().map(|text| {
            div()
                .text_size(theme.metrics.font_size)
                .text_color(theme.colors.text_secondary)
                .child(text.clone())
        });
        div()
            .flex()
            .flex_col()
            .gap(rems_from_px(8.))
            .child(Label::new(self.title.clone()).weight(FontWeight::SEMIBOLD))
            .children(tags)
            .children(paragraphs)
            .into_any_element()
    }
}

/// Empty lines separate paragraphs, which keep their lines without the space between the words.
fn paragraphs(text: &str) -> Vec<SharedString> {
    let mut paragraphs = Vec::new();
    let mut lines: Vec<String> = Vec::new();
    for line in text.lines().chain([""]) {
        let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
        if !line.is_empty() {
            lines.push(line);
        } else if !lines.is_empty() {
            paragraphs.push(lines.join("\n").into());
            lines.clear();
        }
    }
    paragraphs
}
