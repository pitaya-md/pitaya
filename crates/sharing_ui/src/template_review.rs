use std::{rc::Rc, sync::Arc};

use drawing::Drawing;
use gpui::{
    AnyElement, App, FontWeight, InteractiveElement, IntoElement, ListAlignment, ListState,
    ParentElement, SharedString, Styled, div, list, px,
};
use language::{Text, tr};
use markdown::{BlockKind, Document, Section};
use settings_ui::{SettingsRow, SettingsSection};
use templates::Bundle;
use ui::{Label, ThemeContext, Tone, rems_from_px};

use crate::{Draft, Reach};

const HEIGHT: f32 = 280.;
const OVERDRAW: f32 = 400.;
/// A longer line is shown in parts, so that no part is slow to draw.
const LONGEST_LINE: usize = 2000;

#[derive(Clone)]
enum Line {
    Title(SharedString),
    Text(SharedString),
}

/// What a template tells the people who get it.
pub(crate) struct Content {
    /// By title.
    parts: Vec<(String, String)>,
    has_cropped_pictures: bool,
}

/// Everything that leaves the vault when the user publishes a template, before it does.
pub(crate) struct TemplateReview {
    pub draft: Arc<Draft>,
    pub reach: Reach,
    /// The name of the account, which people see with the template.
    publisher: SharedString,
    lines: Rc<[Line]>,
    has_cropped_pictures: bool,
    list: ListState,
}

/// What people outside of the vault get, by title. Example notes are the most private, so they come
/// early.
fn parts(content: &Bundle) -> Result<Vec<(String, String)>, SharedString> {
    let part = |title: Text, text: String| (title.to_string(), text);
    let mut notes = content
        .notes()
        .map_err(|error| sync_ui::sentence(&error))?
        .into_iter();
    let (_, main) = notes.next().unwrap_or_default();
    let mut parts = Vec::new();
    match content {
        Bundle::Note(note) => {
            parts.push(part(tr!("Name"), note.name.clone()));
            parts.push(part(tr!("Description"), note.description.clone()));
            parts.push(part(
                tr!("Folder of New Notes"),
                note.target_folder_pattern.clone(),
            ));
            let file_name = note.file_name_pattern.clone().unwrap_or_default();
            parts.push(part(tr!("Name of New Notes"), file_name));
            let values = note.custom_placeholders.iter().flatten();
            let values: Vec<_> = values
                .map(|(name, value)| format!("{name}: {value}"))
                .collect();
            parts.push(part(tr!("Custom Values"), values.join("\n")));
            parts.push(part(tr!("Text"), main));
        }
        Bundle::Database(preset) => {
            parts.push(part(tr!("Name"), preset.name.clone()));
            parts.push(part(tr!("Description"), preset.hint.clone()));
            parts.extend(notes.map(|(name, text)| (tr!("Example Note “{name}”"), text)));
            let properties = preset.properties.iter().map(|property| {
                let options = property.options.iter().map(|option| option.label.as_str());
                let options = options.collect::<Vec<_>>().join(", ");
                let (name, key, kind) = (&property.name, &property.key, property.kind.name());
                let name = match name == key {
                    true => format!("{name} ({kind})"),
                    false => format!("{name} ({key}, {kind})"),
                };
                match options.is_empty() {
                    true => name,
                    false => format!("{name}: {options}"),
                }
            });
            let properties = properties.collect::<Vec<_>>().join("\n");
            parts.push(part(tr!("Properties and Their Options"), properties));
            parts.push(part(tr!("Views, Filters and Row Templates"), main));
        }
    }
    parts.retain(|(_, text)| !text.trim().is_empty());
    Ok(parts)
}

fn has_cropped_pictures(content: &Bundle) -> bool {
    match content {
        Bundle::Note(note) => crops_pictures(&note.body),
        Bundle::Database(preset) => {
            let samples = preset.samples.iter().map(|sample| &sample.body);
            let templates = preset.templates.iter().map(|template| &template.body);
            samples.chain(templates).any(|text| crops_pictures(text))
        }
    }
}

fn crops_pictures(text: &str) -> bool {
    if !drawing::can_have_drawings(text) {
        return false;
    }
    let is_cropped = |section: Section<'_>, block: &markdown::Block| {
        let BlockKind::Code(code) = &block.kind else {
            return false;
        };
        let slice = |span| &text[section.resolve(span)];
        let language = code
            .fence
            .and_then(|fence| slice(fence.info).split_whitespace().next());
        if !language.is_some_and(drawing::is_drawing) {
            return false;
        }
        let source: String = code.lines.iter().map(|line| slice(line.span)).collect();
        Drawing::parse(&source).is_ok_and(|drawing| drawing.has_cropped_pictures())
    };
    let Ok(document) = Document::parse(text) else {
        return false;
    };
    let mut left: Vec<_> = document
        .sections()
        .flat_map(|section| section.blocks().iter().map(move |block| (section, block)))
        .collect();
    while let Some((section, block)) = left.pop() {
        if is_cropped(section, block) {
            return true;
        }
        left.extend(section.children(block));
    }
    false
}

fn lines_of(text: &str) -> impl Iterator<Item = Line> {
    text.lines().flat_map(|line| {
        let mut rest = line;
        let mut is_first = true;
        std::iter::from_fn(move || {
            if rest.is_empty() && !is_first {
                return None;
            }
            is_first = false;
            let (part, left) = rest.split_at(rest.floor_char_boundary(LONGEST_LINE));
            rest = left;
            Some(Line::Text(part.to_owned().into()))
        })
    })
}

fn show(line: &Line, cx: &App) -> AnyElement {
    match line {
        Line::Title(title) => div()
            .pt(rems_from_px(10.))
            .child(Label::new(title.clone()).weight(FontWeight::SEMIBOLD))
            .into_any_element(),
        Line::Text(text) => div()
            .min_h(rems_from_px(18.))
            .text_color(cx.theme().colors.text_secondary)
            .child(text.clone())
            .into_any_element(),
    }
}

impl TemplateReview {
    /// Slow for a long template.
    pub fn read(draft: &Draft) -> Result<Content, SharedString> {
        draft.check_public()?;
        Ok(Content {
            parts: parts(draft.content())?,
            has_cropped_pictures: has_cropped_pictures(draft.content()),
        })
    }

    pub fn new(draft: Draft, content: Content, reach: Reach, publisher: SharedString) -> Self {
        let lines: Rc<[_]> = content
            .parts
            .into_iter()
            .flat_map(|(title, text)| {
                let lines: Vec<_> = lines_of(&text).collect();
                std::iter::once(Line::Title(title.into())).chain(lines)
            })
            .collect();
        Self {
            draft: Arc::new(draft),
            reach,
            publisher,
            list: ListState::new(lines.len(), ListAlignment::Top, px(OVERDRAW)),
            lines,
            has_cropped_pictures: content.has_cropped_pictures,
        }
    }

    fn terms(&self) -> String {
        let terms = tr!(
            "All of this leaves the vault without encryption. You can stop sharing it later, but \
             the copies that people made stay."
        );
        match self.has_cropped_pictures {
            true => {
                tr!("{terms} Cropped pictures go with the parts that you cropped away.")
            }
            false => terms.to_string(),
        }
    }

    pub fn view(&self, problem: Option<SharedString>, cx: &App) -> AnyElement {
        let who = match self.reach {
            Reach::Market => tr!("Everyone, in the Marketplace of this server"),
            _ => tr!("Everyone who has the link"),
        };
        let row = |id: &'static str, label: Text, text: SharedString| {
            SettingsRow::new(id, label).child(Label::new(text).tone(Tone::Secondary))
        };
        let about = SettingsSection::untitled()
            .child(row("review.who", tr!("Who Can Use It"), who.into()).problem(problem))
            .child(row(
                "review.publisher",
                tr!("Published By"),
                self.publisher.clone(),
            ))
            .footer(self.terms());
        let colors = &cx.theme().colors;
        let lines = self.lines.clone();
        let content = div()
            .debug_selector(|| "review.content".into())
            .h(rems_from_px(HEIGHT))
            .px(rems_from_px(12.))
            .rounded(rems_from_px(8.))
            .border_1()
            .border_color(colors.border)
            .child(
                list(self.list.clone(), move |index, _, cx| {
                    show(&lines[index], cx)
                })
                .size_full(),
            );
        div()
            .flex()
            .flex_col()
            .gap(rems_from_px(12.))
            .child(content)
            .child(about)
            .into_any_element()
    }

    /// The text that shows, for a reader that cannot see it.
    pub fn text(&self) -> String {
        let lines = self.lines.iter().map(|line| match line {
            Line::Title(text) | Line::Text(text) => text.as_str(),
        });
        lines.collect::<Vec<_>>().join("\n")
    }
}

#[cfg(test)]
mod tests {
    use properties::database::Preset;
    use serde_json::Value;

    use super::*;

    const DATABASE: &str = r#"{
        "id": "People",
        "name": "People",
        "hint": "whom I know",
        "dropped": "unread secret",
        "properties": [
            {"key": "mood", "name": "Their mood", "type": "select", "default": "unread secret",
             "options": [{"label": "Angry", "color": "red"}]},
            {"key": "boss", "name": "Boss", "type": "someplugin"}
        ],
        "views": [
            {"type": "board", "name": "Mine", "group": "mood", "columns": ["boss"], "future": "later",
             "filters": [{"key": "boss", "op": "is", "value": "Eve", "more": "beyond"}, "stray"],
             "sort": [{"key": "boss", "dir": "asc"}]}
        ],
        "samples": [
            {"title": "Bob", "values": {"mood": "Angry", "loose": "a debt"}, "body": "one\ntwo"}
        ],
        "rowTemplates": [
            {"name": "Friend", "properties": {"boss": "Max"}, "body": "three\nfour", "new": "five"}
        ]
    }"#;

    /// The texts that a person or a plugin wrote, line by line.
    fn texts(value: &Value, found: &mut Vec<String>) {
        match value {
            Value::String(text) => found.extend(text.lines().map(str::to_owned)),
            Value::Array(items) => items.iter().for_each(|item| texts(item, found)),
            Value::Object(fields) => fields
                .iter()
                .filter(|(key, _)| *key != "color")
                .for_each(|(_, value)| texts(value, found)),
            _ => {}
        }
    }

    #[test]
    fn everything_that_leaves_the_vault_shows() {
        let draft = Draft::of_database(Preset::parse(DATABASE).unwrap()).unwrap();
        let content = TemplateReview::read(&draft).unwrap();
        let shown = TemplateReview::new(draft.clone(), content, Reach::Link, "Ada".into()).text();
        let Bundle::Database(preset) = draft.content() else {
            panic!("not a database");
        };
        let mut sent = Vec::new();
        texts(
            &serde_json::from_str(&preset.to_json().unwrap()).unwrap(),
            &mut sent,
        );
        assert!(
            ["beyond", "two", "later", "five"]
                .iter()
                .all(|text| sent.iter().any(|it| it == text))
        );
        assert!(shown.contains("loose"));
        for text in &sent {
            assert!(shown.contains(text), "{text:?} does not show in\n{shown}");
        }
        assert!(!String::from_utf8_lossy(draft.json()).contains("unread secret"));
    }

    #[test]
    fn a_cropped_picture_in_a_template_is_told() {
        let terms = |crop: &str| {
            let drawing = format!(
                r#"{{"schema":"pitaya.drawing","version":1,"engine":"excalidraw","id":"a","title":"","updatedAt":"","scene":{{"elements":[{{"id":"i","type":"image","x":0,"y":0,"width":9,"height":9,"fileId":"f","crop":{crop}}}],"appState":{{}},"files":{{}}}}}}"#
            );
            let mut preset = Preset::parse(DATABASE).unwrap();
            preset.templates[0].body = format!(
                "- item\n\n  > ```{}\n  > {drawing}\n  > ```",
                drawing::LANGUAGE
            );
            let draft = Draft::of_database(preset).unwrap();
            let content = TemplateReview::read(&draft).unwrap();
            TemplateReview::new(draft, content, Reach::Link, "Ada".into()).terms()
        };
        let part = r#"{"x":0,"y":0,"width":5,"height":5,"naturalWidth":9,"naturalHeight":9}"#;
        assert!(terms(part).contains("Cropped pictures"));
        assert!(!terms("null").contains("Cropped pictures"));
    }
}
