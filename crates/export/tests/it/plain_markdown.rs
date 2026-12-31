use export::{plain_markdown, read_page};
use pretty_assertions::assert_eq;

const PNG: &[u8] = &[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];

fn shown(note: &str) -> String {
    let page = read_page("Plan", note, &[], &Default::default(), &mut |_| {
        Some(PNG.to_vec())
    })
    .unwrap();
    plain_markdown(&page, &mut |_| "picture-1".to_owned())
}

#[test]
fn markdown_for_readers_has_only_what_the_page_shows() {
    let note = "---\nsalary: secret\n---\n# Plan\n\n[[secret/Layoffs|the plan]] %%secret%% \
                [x](secret.md) ![[secret/sea.png|80]] <b title=\"secret\">bold</b>\n\n\
                <!-- secret -->\n\n[a]: secret.md\n\n[web](https://a.example) #tag\n\n\
                ```mermaid\n%% secret\nA --> B\n```\n\n```pitaya-draw\n{\"secret\": 1}\n```\n\n\
                ```cortex-draw\n{\"secret\": 1}\n```\n";
    assert_eq!(
        shown(note),
        "# Plan\n\nthe plan  x ![|80](picture-1) **bold**\n\n\
         [web](<https://a.example>) #tag\n\nMermaid diagram\n\nDrawing\n\nDrawing\n"
    );
}
