use gpui::{
    AppContext, Context, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement,
    Render, Role, SharedString, StatefulInteractiveElement, Styled, Window, div,
    prelude::FluentBuilder, relative,
};
use language::tr;
use markdown::Frontmatter;
use markdown_ui::ReadingText;
use properties::{PropertyMap, to_json};
use serde_json::Value as Json;
use ui::{Label, LabelSize, ThemeContext, Tone, rems_from_px};

const NAME_WIDTH: f32 = 130.;

/// How a note made from a template starts: its title, its properties and its text.
pub struct NoteLook {
    title: SharedString,
    properties: Vec<(SharedString, SharedString)>,
    text: Option<Entity<ReadingText>>,
}

impl NoteLook {
    pub fn new(
        title: impl Into<SharedString>,
        content: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let frontmatter = Frontmatter::read(content);
        let start = frontmatter.as_ref().map_or(0, |found| found.range().end);
        let properties = frontmatter
            .as_ref()
            .and_then(|found| PropertyMap::from_frontmatter(found).ok())
            .unwrap_or_default();
        let properties = properties.iter();
        let properties = properties.map(|(name, value)| {
            let name = SharedString::from(name.to_owned());
            (name, plain(&to_json(value)).into())
        });
        let text = content[start..].trim();
        let text = (!text.is_empty()).then(|| {
            let text = SharedString::from(text.to_owned());
            cx.new(|cx| ReadingText::new(text, window, cx))
        });
        Self {
            title: title.into(),
            properties: properties.collect(),
            text,
        }
    }
}

fn plain(value: &Json) -> String {
    match value {
        Json::Null => String::new(),
        Json::Bool(true) => tr!("Yes").to_string(),
        Json::Bool(false) => tr!("No").to_string(),
        Json::String(text) => text.trim().to_owned(),
        Json::Array(values) => values.iter().map(plain).collect::<Vec<_>>().join(", "),
        value => value.to_string(),
    }
}

impl Render for NoteLook {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let rows = self.properties.iter().map(|(name, value)| {
            let value = match value.is_empty() {
                true => Label::new(tr!("Empty")).tone(Tone::Muted),
                false => Label::new(value.clone()),
            };
            div()
                .flex()
                .items_start()
                .gap(rems_from_px(12.))
                .py(rems_from_px(6.))
                .child(
                    div()
                        .flex_none()
                        .w(rems_from_px(NAME_WIDTH))
                        .child(Label::new(name.clone()).tone(Tone::Secondary)),
                )
                .child(div().flex_1().min_w_0().child(value))
        });
        let properties = (!self.properties.is_empty()).then(|| {
            div()
                .px(rems_from_px(14.))
                .py(rems_from_px(6.))
                .rounded(theme.metrics.card_radius)
                .bg(theme.colors.background_secondary)
                .children(rows)
        });
        div()
            .flex()
            .flex_col()
            .gap(rems_from_px(14.))
            .child(
                div()
                    .id("note-look-title")
                    .text_size(rems_from_px(20.))
                    .line_height(relative(1.3))
                    .font_weight(FontWeight::MEDIUM)
                    .role(Role::Heading)
                    .child(self.title.clone()),
            )
            .children(properties)
            .map(|look| match &self.text {
                Some(text) => look.child(text.clone()),
                None if self.properties.is_empty() => look.child(
                    Label::new(tr!("The note starts empty"))
                        .size(LabelSize::Small)
                        .tone(Tone::Muted),
                ),
                None => look,
            })
    }
}
