use pretty_assertions::assert_eq;

use super::*;
use crate::{NoteReader, NoteSection, RenderedSection};

/// Splits a note at its empty lines.
struct Paragraphs;

impl NoteReader for Paragraphs {
    fn metadata(&self, _text: &str) -> crate::FileMetadata {
        crate::FileMetadata::default()
    }

    fn sections(&self, text: &str) -> Vec<NoteSection> {
        let mut line = 0;
        text.split("\n\n")
            .map(|block| {
                let start = line;
                let count = block.lines().count();
                line += count + 1;
                let html = match block.strip_prefix("```shout\n") {
                    Some(code) => format!(
                        "<pre><code class=\"language-shout\">{}</code></pre>",
                        code.trim_end_matches("```")
                    ),
                    None => format!("<p onclick=\"steal()\">{block}</p><script>1</script>"),
                };
                NoteSection {
                    html,
                    line_start: start,
                    line_end: start + count - 1,
                }
            })
            .collect()
    }
}

const PROCESSORS: &str = "onload() {
    this.registerMarkdownCodeBlockProcessor('shout', async (source, el, ctx) => {
        await Promise.resolve();
        const info = ctx.getSectionInfo(el);
        const lines = info.text.split('\\n').slice(info.lineStart, info.lineEnd + 1);
        el.createEl('b', { text: `${source.toUpperCase()} from ${ctx.sourcePath}, ${lines.length} lines` });
        class Child extends obsidian.MarkdownRenderChild {
            onload() { new obsidian.Notice('child loaded') }
            onunload() { new obsidian.Notice('child unloaded') }
        }
        ctx.addChild(new Child(el));
    });
    const mark = this.registerMarkdownPostProcessor((el) => {
        for (const p of el.querySelectorAll('p')) if (p.textContent === 'mark me') p.addClass('marked');
        if (el.textContent === 'break') throw new Error('one processor broke');
    }, 10);
    if (mark.sortOrder !== 10) throw new Error('sort order');
}";

fn note() -> Arc<MemoryHost> {
    let text = "first\n\n```shout\nhey\n```\n\nmark me\n\nbreak".to_owned();
    Arc::new(MemoryHost::new([(path("Note.md"), text)]).with_reader(Paragraphs))
}

#[test]
fn processors_change_the_sections_they_are_for() {
    let host = note();
    let plugin = obsidian(&host, PROCESSORS);
    let events = host.take_events();
    let processors: Vec<_> = events
        .iter()
        .filter_map(|event| match event {
            PluginEvent::ProcessorAdded(processor) => {
                Some((processor.language.as_deref(), processor.sort_order))
            }
            _ => None,
        })
        .collect();
    assert_eq!(processors, [(Some("shout"), 0.0), (None, 10.0)]);

    let shown = host.show(&path("Note.md"));
    let rendered: Vec<RenderedSection> = shown
        .iter()
        .map(|section| plugin.render_section(section).wait_blocking().unwrap())
        .collect();
    let changed: Vec<_> = rendered.iter().map(|it| it.changed).collect();
    assert_eq!(changed, [false, true, true, false]);
    {
        let document = plugin.document().lock().unwrap();
        assert_eq!(document.text_content(rendered[0].node), "first");
        assert_eq!(
            document.text_content(rendered[1].node),
            "HEY from Note.md, 3 lines"
        );
        assert!(document.find_class("marked").is_some());
        assert!(document.find_class("block-language-shout").is_some());
    }
    let events = host.take_events();
    assert!(events.iter().any(
        |event| matches!(event, PluginEvent::NoticeShown { text, .. } if text == "child loaded")
    ));
    assert!(events.iter().any(
        |event| matches!(event, PluginEvent::Failed(failure) if failure.message == "one processor broke")
    ));

    plugin.release_section(shown[1].id).wait_blocking().unwrap();
    assert!(host.take_events().iter().any(
        |event| matches!(event, PluginEvent::NoticeShown { text, .. } if text == "child unloaded")
    ));
    {
        let document = plugin.document().lock().unwrap();
        assert_eq!(document.find_class("block-language-shout"), None);
        assert!(document.find_class("marked").is_some());
    }
    plugin.disable().wait_blocking().unwrap();
    let removed = host
        .take_events()
        .iter()
        .filter(|event| matches!(event, PluginEvent::ProcessorRemoved { .. }))
        .count();
    assert_eq!(removed, 2);
    let document = plugin.document().lock().unwrap();
    assert_eq!(document.find_class("markdown-preview-view"), None);
}

#[test]
fn a_plugin_that_may_not_read_notes_sees_no_section() {
    let host = note();
    let plugin = start(
        &host,
        PluginSpec {
            granted: Permission::ALL
                .into_iter()
                .filter(|&permission| permission != Permission::VaultRead)
                .collect(),
            ..obsidian_spec("test-plugin", "onload() {}")
        },
    );
    plugin.load().wait_blocking().unwrap();
    let section = &host.show(&path("Note.md"))[0];
    assert_eq!(
        plugin.render_section(section).wait_blocking(),
        Err(PluginError::Denied(crate::HostError::PermissionDenied(
            Permission::VaultRead
        )))
    );
}
