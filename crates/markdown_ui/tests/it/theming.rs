use crate::support::{look_in, style};
use css::{ColorScheme, Environment};
use editor::Buffer;
use gpui::{Hsla, px, rgb};
use markdown_ui::{MarkdownStyle, Preview, PreviewContext};
use pretty_assertions::assert_eq;
use std::sync::Arc;
use theme::Manifest;

fn themed(css: &str) -> Arc<MarkdownStyle> {
    let manifest = Manifest::parse(
        r#"{
            "id": "test",
            "name": "test",
            "displayName": "Test",
            "author": "Test",
            "version": "1.0.0",
            "colorschemes": { "dark": "dark.css", "light": "light.css" }
        }"#,
    )
    .unwrap();
    let environment = Environment {
        viewport_width: 1280.,
        viewport_height: 800.,
        color_scheme: ColorScheme::Light,
        font_size: 16.,
    };
    style(&theme::resolve(&manifest, css, environment).theme)
}

fn preview(source: &str, style: Arc<MarkdownStyle>) -> Preview {
    let context = PreviewContext::new(style, |_| None);
    Preview::new(&Buffer::new(source).snapshot(), context).unwrap()
}

fn color(hex: u32) -> Hsla {
    rgb(hex).into()
}

#[test]
fn tokens_of_a_theme_reach_the_note() {
    let style = themed(
        ".theme-test-light {
            --bg-primary: #ffffff;
            --text-primary: #112233;
            --h1-font-size: 40px;
            --markdown-inline-code-color: #ff0000;
            --markdown-content-width: 500px;
            --markdown-content-gutter: 50px;
        }",
    );
    assert_eq!(style.page_color(), color(0xffffff));
    assert_eq!(style.editor_style().text.color, color(0x112233));
    assert_eq!(style.editor_style().max_text_width, Some(px(400.)));
    let source = "# title\n\n`code`";
    let preview = preview(source, style);
    let title = look_in(&preview, source, "title");
    assert_eq!(title.font_size, px(40.).into());
    assert_eq!(look_in(&preview, source, "code").color, color(0xff0000));
}
