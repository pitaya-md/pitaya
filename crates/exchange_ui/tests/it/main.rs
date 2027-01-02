#![allow(
    clippy::unwrap_used,
    reason = "helpers outside #[test] functions unwrap too"
)]

mod notion;
mod plugins;

use std::{fs, io::Write, path::Path, sync::Arc};

use gpui::{App, TestAppContext};
use plugin_ui::SecretKeeper;
use pretty_assertions::assert_eq;
use secrets::MemorySecrets;
use settings::{Assignment, ColorScheme};
use sync_client::{DeviceInfo, SystemClock};
use sync_test_server::TestServer;
use sync_ui::SyncServices;
use tempfile::TempDir;
use test_window::TestWindow;
use workspace::Commands;

fn init(cx: &mut App) {
    cx.set_global(SecretKeeper(Arc::new(MemorySecrets::default())));
    cx.set_global(SyncServices {
        official: None,
        plans: None,
        device: DeviceInfo {
            name: "Computer".to_owned(),
            kind: "linux".to_owned(),
        },
        transport: Arc::new(TestServer::new(Arc::new(SystemClock))),
        secrets: Arc::new(MemorySecrets::default()),
        clock: Arc::new(SystemClock),
    });
    live_index::init(cx);
    link_rename::init(cx).unwrap();
    database_ui::init(cx).unwrap();
    sync_ui::init(cx).unwrap();
    exchange_ui::init(cx).unwrap();
}

/// Runs a command that asks for a file, and names one in the dialog. Returns what the command
/// wrote.
fn export(id: &str, name: &str, window: &TestWindow, cx: &mut TestAppContext) -> Option<String> {
    let bytes = export_bytes(id, name, window, cx)?;
    Some(String::from_utf8(bytes).unwrap())
}

fn export_bytes(
    id: &str,
    name: &str,
    window: &TestWindow,
    cx: &mut TestAppContext,
) -> Option<Vec<u8>> {
    let folder = tempfile::tempdir().unwrap();
    export_into(folder.path(), id, name, window, cx);
    let mut files = fs::read_dir(folder.path()).unwrap();
    let file = files.next()?.unwrap().path();
    assert!(files.next().is_none(), "nothing else is left in the folder");
    Some(fs::read(file).unwrap())
}

fn run(id: &str, window: &TestWindow, cx: &mut TestAppContext) {
    let action = cx.update(|cx| Commands::get(id, cx).unwrap().action().boxed_clone());
    window.update(cx, |_, window, cx| window.dispatch_action(action, cx));
    cx.run_until_parked();
}

fn export_into(folder: &Path, id: &str, name: &str, window: &TestWindow, cx: &mut TestAppContext) {
    run(id, window, cx);
    let path = folder.join(name);
    cx.simulate_new_path_selection(|_| Some(path));
    cx.run_until_parked();
}

#[gpui::test]
fn a_note_goes_out_with_the_last_words_and_its_pictures(cx: &mut TestAppContext) {
    let svg = "<svg xmlns='http://www.w3.org/2000/svg'/>";
    let files = [("Trip.md", "Sea ![[sea.svg]]"), ("Pictures/sea.svg", svg)];
    let window = TestWindow::new(&files, init, cx);
    window.open_note("Trip.md", cx);
    window.keys("cmd-down", cx);
    window.typed(" at night", cx);

    let html = export("export.active-html", "Trip.html", &window, cx).unwrap();
    assert!(html.contains("data:image/svg+xml;base64,"));
    assert!(html.contains(" at night</p>"));
}

#[gpui::test]
fn a_note_goes_out_as_a_pdf(cx: &mut TestAppContext) {
    let window = TestWindow::new(&[("Trip.md", "Sea")], init, cx);
    window.open_note("Trip.md", cx);
    let pdf = export_bytes("export.active-pdf", "Trip.pdf", &window, cx).unwrap();
    assert!(pdf.starts_with(b"%PDF-"));
}

#[gpui::test]
fn a_name_without_an_extension_replaces_no_file(cx: &mut TestAppContext) {
    let window = TestWindow::new(&[("Trip.md", "Sea")], init, cx);
    window.open_note("Trip.md", cx);
    let folder = TempDir::new().unwrap();
    let mine = folder.path().join("Trip.html");
    fs::write(&mine, "mine").unwrap();

    export_into(folder.path(), "export.active-html", "Trip", &window, cx);
    assert_eq!(fs::read_to_string(&mine).unwrap(), "mine");
    export_into(
        folder.path(),
        "export.active-html",
        "Trip.html",
        &window,
        cx,
    );
    assert!(fs::read_to_string(&mine).unwrap().contains("Sea"));
}

#[gpui::test]
fn csv_has_the_rows_of_a_database_or_the_table_of_a_note(cx: &mut TestAppContext) {
    let books = "---\ndatabase:\n  version: 1\n  views:\n    \
        - {id: a, type: table, columns: [pages], sort: [{key: pages, dir: desc}]}\n---\n";
    let files = [
        ("Books/Books.md", books),
        ("Books/Dune.md", "---\npages: 600\n---\n"),
        ("Books/Emma.md", "---\npages: 900\n---\n"),
        ("Table.md", "|a|b|\n|-|-|\n|*1*|=2|"),
        ("Plain.md", "no table"),
    ];
    let window = TestWindow::new(&files, init, cx);
    let mut csv = |note: &str| {
        window.open_note(note, cx);
        cx.run_until_parked();
        export("export.active-csv", "out.csv", &window, cx)
    };
    let books = csv("Books/Books.md").unwrap();
    assert_eq!(books, "\u{feff}Name,Pages\r\nEmma,900\r\nDune,600\r\n");
    assert_eq!(csv("Table.md").unwrap(), "\u{feff}a,b\r\n1,'=2\r\n");
    assert_eq!(csv("Plain.md"), None);
}

const STYLE_SETTINGS: &str = r#"["obsidian-style-settings"]"#;
const CHOICE: &str = r#"{"dusk@@plain": true}"#;
const THEME_WITH_OPTION: &str = "/* @settings
name: Dusk
id: dusk
settings:
    - id: plain
      title: Plain
      type: class-toggle
*/
.theme-dark { --background-primary: #101820 }
.plain.theme-dark { --background-primary: #202020 }";

#[gpui::test]
fn an_obsidian_vault_comes_in_with_its_settings(cx: &mut TestAppContext) {
    let theirs = TempDir::new().unwrap();
    let folder = theirs.path().join("Notes");
    for (path, text) in [
        ("Home.md", "[[Plan]]"),
        ("Plan.md", "theirs"),
        ("Models/Day.md", "# {{title}}"),
        (
            ".obsidian/app.json",
            r#"{"attachmentFolderPath": "Files", "userIgnoreFilters": ["Models/"]}"#,
        ),
        (
            ".obsidian/daily-notes.json",
            r#"{"folder": "Days", "template": "Models/Day"}"#,
        ),
        (
            ".obsidian/bookmarks.json",
            r#"{"items": [{"type": "file", "path": "Home.md"}]}"#,
        ),
        (".obsidian/types.json", r#"{"types": {"pages": "number"}}"#),
        (
            ".obsidian/hotkeys.json",
            r#"{"editor:toggle-bold": [{"modifiers": ["Mod", "Shift"], "key": "J"}],
                "graph:open": [{"modifiers": ["Mod", "Alt"], "key": "U"}],
                "file-explorer:new-file": [{"modifiers": ["Mod", "Alt"], "key": "Y"}]}"#,
        ),
        (
            ".obsidian/graph.json",
            r#"{"search": "line:(tag:#a)", "showTags": true, "showArrow": true,
                "linkDistance": 120, "repelStrength": 90,
                "colorGroups": [{"query": "path:Models", "color": {"a": 1, "rgb": 255}}]}"#,
        ),
        (
            ".obsidian/appearance.json",
            r#"{"cssTheme": "Dusk", "theme": "obsidian", "baseFontSize": 18}"#,
        ),
        (".obsidian/themes/Dusk/theme.css", THEME_WITH_OPTION),
        (".obsidian/community-plugins.json", STYLE_SETTINGS),
        (
            ".obsidian/plugins/obsidian-style-settings/data.json",
            CHOICE,
        ),
    ] {
        let location = folder.join(path);
        fs::create_dir_all(location.parent().unwrap()).unwrap();
        fs::write(location, text).unwrap();
    }
    let window = TestWindow::new(
        &[
            ("Plan.md", "mine"),
            ("Notes/a.md", "mine"),
            (
                ".pitaya/hotkeys.json",
                r#"{"file.save": {"keys": "mod+alt+u"}, "file.new": {"keys": "mod+alt+k"}}"#,
            ),
        ],
        init,
        cx,
    );
    let root = window.folder.path().canonicalize().unwrap();
    let mine = graph_ui::Options {
        link_distance: 60.,
        ..graph_ui::Options::default()
    };
    cx.update(|cx| mine.clone().save(&root, cx));

    run("import.app", &window, cx);
    window.click("import.obsidian", cx);
    cx.simulate_path_prompt_response(|_| Some(vec![folder.clone()]));
    cx.run_until_parked();
    window.click("obsidian.settings", cx);
    window.click("obsidian.start", cx);
    cx.run_until_parked();
    assert!(window.shows("import-status", cx));
    run("import.show-result", &window, cx);
    assert!(window.shows("import.done", cx));

    assert_eq!(
        window.on_disk("Notes 2/Home.md").unwrap(),
        "[[Notes 2/Plan]]"
    );
    assert_eq!(window.on_disk("Plan.md").unwrap(), "mine");
    let bookmarks = window.on_disk(".pitaya/bookmarks.json").unwrap();
    assert!(bookmarks.contains("Notes 2/Home.md"));
    assert!(
        window
            .on_disk(".pitaya/schema/properties.json")
            .unwrap()
            .contains("pages")
    );
    let vault = window.vault(cx);
    vault.read_with(cx, |vault, cx| {
        let settings = vault.settings(cx);
        assert_eq!(&*settings.editor.image_folder, "Notes 2/Files");
        assert_eq!(&*settings.daily_notes.folder, "Notes 2/Days");
        assert!(!settings.daily_notes.template.is_empty());
        assert_eq!(settings.files.exclude_patterns.len(), 3);
        assert_eq!(&*settings.appearance.theme, "obsidian-dusk");
        let options = &settings.appearance.theme_options["obsidian-dusk"];
        assert_eq!(options, &serde_json::json!({ "plain": true }));
        assert_eq!(settings.appearance.color_scheme, ColorScheme::Dark);
        assert_eq!(settings.appearance.editor_font_size.get(), 18.);
        let themes = vault.config().read(cx).themes();
        assert_eq!(&*themes[0].manifest.display_name, "Dusk (Obsidian)");
        let group = graph_ui::Group {
            search: "path:Models".into(),
            color: theme::parse_option_color("#0000ff").unwrap(),
        };
        let graph = graph_ui::Options {
            tags: true,
            arrows: true,
            repel_force: 20.,
            groups: vec![group],
            ..mine
        };
        assert_eq!(graph_ui::Options::of_vault(&root, cx), graph);

        let hotkeys = vault.config().read(cx).hotkeys.read(cx).get();
        let keys = |id: &str| match &hotkeys.get(id)?.keys {
            Assignment::Keys(keys) => Some(keys.to_string()),
            _ => None,
        };
        assert_eq!(keys("format.bold").as_deref(), Some("mod+shift+j"));
        assert_eq!(keys("file.new").as_deref(), Some("mod+alt+k"));
        assert_eq!(keys("view.graph"), None);
    });
}

#[gpui::test]
fn notebooks_of_evernote_come_with_the_keyboard_alone(cx: &mut TestAppContext) {
    let window = TestWindow::new(&[], init, cx);
    let exports = TempDir::new().unwrap();
    let files = ["Home", "Work"].map(|name| {
        let file = exports.path().join(format!("{name}.enex"));
        let note =
            "<note><title>Day</title><content><![CDATA[<en-note>Hi</en-note>]]></content></note>";
        fs::write(&file, format!("<en-export>{note}</en-export>")).unwrap();
        file
    });

    run("import.app", &window, cx);
    window.keys("down tab down up down down enter", cx);
    cx.simulate_path_prompt_response(|options| {
        assert!(options.multiple);
        Some(files.to_vec())
    });
    cx.run_until_parked();
    window.keys("enter", cx);
    cx.run_until_parked();
    assert!(
        window
            .on_disk("Evernote/Home/Day.md")
            .unwrap()
            .ends_with("Hi")
    );
    assert_eq!(
        window.on_disk("Evernote/Work/Day.md"),
        None,
        "it is the same note"
    );
}

#[gpui::test]
fn an_export_of_notion_becomes_a_folder_of_notes(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let folder = tempfile::tempdir().unwrap();
    let archive = |name: &str, path: &str, text: &str| {
        let location = folder.path().join(name);
        let mut writer = zip::ZipWriter::new(fs::File::create(&location).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        writer.start_file(path, options).unwrap();
        writer.write_all(text.as_bytes()).unwrap();
        writer.finish().unwrap();
        location
    };
    let id = "1590080aa5a3802488c2e857dea7aa7d";
    let page = "<article class=\"page\"><table class=\"properties\"><tr class=\"property-row-checkbox\">\
                <th>Done</th><td><div class=\"checkbox checkbox-on\"></div></td></tr></table>\
                <div class=\"page-body\"><p>Hi</p></div></article>";
    let html = archive("html.zip", &format!("Tasks/Plan {id}.html"), page);
    let markdown = archive("markdown.zip", &format!("Plan {id}.md"), "# Plan");
    let other = archive("other.zip", "readme.md", "# Plan");
    let window = TestWindow::new(&[("Notion/a.md", "mine")], init, cx);

    run("import.notion", &window, cx);
    cx.simulate_path_prompt_response(|_| Some(vec![other]));
    cx.run_until_parked();
    assert!(window.shows("notion.refused", cx));
    window.keys("escape", cx);

    run("import.notion", &window, cx);
    cx.simulate_path_prompt_response(|_| Some(vec![markdown]));
    cx.run_until_parked();
    assert!(window.shows("notion.untyped", cx));
    window.keys("escape", cx);

    run("import.notion", &window, cx);
    cx.simulate_path_prompt_response(|_| Some(vec![html]));
    cx.run_until_parked();
    assert!(!window.shows("notion.untyped", cx));
    window.click("notion.start", cx);
    cx.run_until_parked();
    run("import.show-result", &window, cx);
    assert!(window.shows("import.done", cx));
    let plan = window.on_disk("Notion 2/Tasks/Plan.md").unwrap();
    assert_eq!(plan, "---\ndone: true\n---\nHi\n");
    let schema = window.on_disk(".pitaya/schema/properties.json").unwrap();
    assert!(schema.contains("\"key\": \"done\""), "{schema}");
    assert_eq!(window.on_disk("Notion/a.md").unwrap(), "mine");
}

#[gpui::test]
fn themes_of_obsidian_leave_the_look_of_a_shared_vault(cx: &mut TestAppContext) {
    let link = r#"{
        "config": {"enabled": false, "remoteVaultId": "3b241101-e2bb-4255-8caf-4136c566a900"},
        "preferences": {"syncSettings": true}
    }"#;
    let files = [
        (".pitaya/sync.json", link),
        (".obsidian/appearance.json", r#"{"cssTheme": "Dusk-Dawn"}"#),
        (
            ".obsidian/themes/Dusk Dawn/theme.css",
            "body { --background-primary: #101820 }",
        ),
        (".obsidian/themes/Dusk-Dawn/theme.css", THEME_WITH_OPTION),
        (".obsidian/community-plugins.json", STYLE_SETTINGS),
        (
            ".obsidian/plugins/obsidian-style-settings/data.json",
            CHOICE,
        ),
    ];
    let window = TestWindow::new(&files, init, cx);
    cx.run_until_parked();
    for _ in 0..2 {
        run("import.obsidian-settings", &window, cx);
        window.click("obsidian.start", cx);
        cx.run_until_parked();
        run("import.show-result", &window, cx);
        assert!(window.shows("import.done", cx));
        window.keys("escape", cx);
        let made = window.on_disk(".pitaya/themes/obsidian-dusk-dawn/pitaya.json");
        if let Some(made) = made {
            let folder = window
                .folder
                .path()
                .join(".pitaya/themes/obsidian-dusk-dawn");
            fs::write(folder.join("manifest.json"), made).unwrap();
            fs::remove_file(folder.join("pitaya.json")).unwrap();
        }
    }

    window.vault(cx).read_with(cx, |vault, cx| {
        assert_eq!(&*vault.settings(cx).appearance.theme, "default");
        assert!(vault.settings(cx).appearance.theme_options.is_empty());
        let themes = vault.config().read(cx).themes();
        let mut names: Vec<_> = themes
            .iter()
            .map(|theme| (&*theme.manifest.name, &*theme.manifest.display_name))
            .collect();
        names.sort_unstable();
        assert_eq!(
            names,
            [
                ("obsidian-dusk-dawn", "Dusk Dawn (Obsidian)"),
                ("obsidian-dusk-dawn-2", "Dusk-Dawn (Obsidian)"),
            ]
        );
    });
}
