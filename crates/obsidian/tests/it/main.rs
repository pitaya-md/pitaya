#![allow(
    clippy::unwrap_used,
    reason = "helpers outside #[test] functions unwrap too"
)]

use std::{
    fs,
    path::Path,
    sync::Arc,
    time::{Duration, UNIX_EPOCH},
};

use base64ct::{Base64, Encoding};
use css::{ColorScheme, Longhand};
use import::{ImportError, LeftOutReason, Progress, Record, Target};
use notes_index::{Index, Snapshot};
use obsidian::{
    Appearance, Attachments, DailyNotes, Finding, FontReason, Graph, GraphGroup, PluginError,
    PropertyKind, Scheme, Source, SourceError, Template, ThemeError, Trial, import,
};
use pretty_assertions::assert_eq;
use serde_json::{Map, Value, json};
use tempfile::TempDir;
use theme::{Hook, Manifest};
use vault::{Vault, VaultPath};

fn folder(files: &[(&str, &str)]) -> TempDir {
    let folder = tempfile::tempdir().unwrap();
    for (path, text) in files {
        let location = folder.path().join(path);
        fs::create_dir_all(location.parent().unwrap()).unwrap();
        fs::write(location, text).unwrap();
    }
    folder
}

fn path(text: &str) -> VaultPath {
    VaultPath::parse(text).unwrap()
}

fn index(vault: &Vault) -> Snapshot {
    let mut index = Index::open(vault.clone(), &vault.snapshot()).unwrap();
    while index.read_batch() {}
    index.snapshot()
}

fn target(vault: &Vault, folder: &str) -> Target {
    Target {
        vault: vault.clone(),
        index: index(vault),
        folder: path(folder),
        record: Record::default(),
        progress: Arc::new(Progress::default()),
    }
}

fn read(folder: &TempDir, path: &str) -> String {
    fs::read_to_string(folder.path().join(path)).unwrap()
}

#[test]
fn links_lead_where_they_led_and_everything_else_stays() {
    let theirs = folder(&[
        (
            "Home.md",
            "[[Plan]] [[Work/Plan|x]] ![[sea.png]] [y](Work/Plan.md#Now) [[Gone]]",
        ),
        (
            "Work/Plan.md",
            "---\nup: \"[[Home]]\"\n---\r\n[[Home]] \r\n",
        ),
        (
            "Work/Windows.md",
            "\u{feff}[[Plan]]\r\n![[sea.png|100]]\r\n",
        ),
        ("Files/sea.png", "theirs"),
        ("Empty/Deep/x.bin", "\u{0}"),
        (".trash/Old.md", "old"),
    ]);
    fs::write(theirs.path().join("Work/Latin.md"), b"caf\xe9 [[Plan]]").unwrap();
    fs::create_dir(theirs.path().join("Nothing")).unwrap();
    let old = UNIX_EPOCH + Duration::from_secs(1_000_000_000);
    let home = fs::File::options()
        .write(true)
        .open(theirs.path().join("Home.md"));
    home.unwrap().set_modified(old).unwrap();
    let mine = folder(&[("Plan.md", "mine"), ("sea.png", "mine")]);
    let (vault, _events) = Vault::open(mine.path()).unwrap();

    let source = Source::read_for(theirs.path(), vault.location()).unwrap();
    let target = target(&vault, "Import");
    let (done, _) = import(&source, &target).unwrap();

    assert_eq!(
        (done.notes, done.attachments, target.progress.done()),
        (4, 2, 6)
    );
    assert_eq!(done.left_out, []);
    assert_eq!(
        read(&mine, "Import/Home.md"),
        "[[Work/Plan]] [[Import/Work/Plan|x]] ![[Files/sea.png]] [y](Work/Plan.md#Now) [[Gone]]"
    );
    let copied = fs::metadata(mine.path().join("Import/Home.md")).unwrap();
    assert_eq!(copied.modified().unwrap(), old);
    assert_eq!(
        read(&mine, "Import/Work/Windows.md"),
        "\u{feff}[[Work/Plan]]\r\n![[Files/sea.png|100]]\r\n"
    );
    for same in [
        "Work/Plan.md",
        "Work/Latin.md",
        "Files/sea.png",
        "Empty/Deep/x.bin",
    ] {
        let read = |folder: &Path| fs::read(folder.join(same)).unwrap();
        assert_eq!(
            read(&mine.path().join("Import")),
            read(theirs.path()),
            "{same}"
        );
    }
    assert!(mine.path().join("Import/Nothing").is_dir());
    assert!(!mine.path().join("Import/.trash").exists());
    assert_eq!(
        (read(&mine, "Plan.md"), read(&mine, "sea.png")),
        ("mine".into(), "mine".into())
    );
    assert!(read(&theirs, "Home.md").starts_with("[[Plan]]"));
}

#[test]
fn an_import_into_a_folder_with_notes_replaces_none() {
    let theirs = folder(&[("a.md", "[[b]]"), ("b.md", "[[a]]")]);
    let mine = folder(&[("Taken/a.md", "mine")]);
    let (vault, _events) = Vault::open(mine.path()).unwrap();
    let source = Source::read(theirs.path()).unwrap();

    let cancelled = target(&vault, "New");
    cancelled.progress.cancel();
    let (stopped, _) = import(&source, &cancelled).unwrap();
    assert!(matches!(stopped.stopped, Some(ImportError::Cancelled)));
    assert_eq!(stopped.missing, ["a.md", "b.md"]);
    assert!(!mine.path().join("New").exists());

    let (done, _) = import(&source, &target(&vault, "Taken")).unwrap();
    assert_eq!((done.notes, done.report), (2, None));
    assert_eq!(read(&mine, "Taken/a.md"), "mine");
    assert_eq!(read(&mine, "Taken/a 2.md"), "[[b]]");
    assert_eq!(read(&mine, "Taken/b.md"), "[[a 2]]");
}

#[test]
fn a_vault_is_not_imported_into_itself() {
    let outer = folder(&[("vault/a.md", ""), ("vault/inner/b.md", "")]);
    let vault = outer.path().join("vault");
    let read = |location: &Path| Source::read_for(location, &vault);
    assert!(matches!(read(outer.path()), Err(SourceError::AroundVault)));
    assert!(matches!(read(&vault), Err(SourceError::InsideVault)));
    assert!(matches!(
        read(&vault.join("inner")),
        Err(SourceError::InsideVault)
    ));
}

#[cfg(unix)]
#[test]
fn what_cannot_come_along_is_named() {
    let secret = folder(&[("secret.md", "secret")]);
    let theirs = folder(&[("a.md", ""), (".Far.md.icloud", ""), ("b\\c.md", "")]);
    std::os::unix::fs::symlink(secret.path(), theirs.path().join("link")).unwrap();
    let mine = folder(&[]);
    let (vault, _events) = Vault::open(mine.path()).unwrap();

    let source = Source::read(theirs.path()).unwrap();
    let target = target(&vault, "Import");
    let (done, _) = import(&source, &target).unwrap();
    let mut left_out: Vec<_> = done
        .left_out
        .into_iter()
        .map(|it| (it.path, it.reason))
        .collect();
    left_out.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(
        left_out,
        [
            (".Far.md.icloud".into(), LeftOutReason::NotDownloaded),
            ("b\\c.md".into(), LeftOutReason::UnsupportedName),
            ("link".into(), LeftOutReason::Symlink),
        ]
    );
    assert!(!mine.path().join("Import/link").exists());
}

const BOARD: &str = r#"{
	"nodes":[
		{"id":"a","type":"file","file":"Note.md","x":0,"y":0,"width":250,"height":60,"own":1},
		{"id":"b","type":"text","text":"See [[Note]]","x":0,"y":90,"width":250,"height":60}
	],
	"edges":[]
}"#;

#[test]
fn settings_of_obsidian_find_their_counterparts() {
    let theirs = folder(&[
        ("Note.md", "```dataview\nTABLE\n```\n<% tp.date.now() %>"),
        (
            "Jobs.md",
            "> ```dataview\n> LIST\n> FROM #a AND \"Old [1]\"\n> ```",
        ),
        (
            "Models/Day.md",
            "# {{title}}\n{{date}} {{time:HH[h]}} {{ other }} [[Note]]",
        ),
        ("Board.canvas", BOARD),
        (
            ".obsidian/app.json",
            r#"{"attachmentFolderPath": "Files", "userIgnoreFilters": ["Old [1]/", "draft", "/x+/"]}"#,
        ),
        (
            ".obsidian/daily-notes.json",
            r#"{"folder": "Days", "format": "MMMM D", "template": "Models/Day"}"#,
        ),
        (
            ".obsidian/templates.json",
            r#"{"folder": "Models", "dateFormat": "DD/MM/YYYY"}"#,
        ),
        (
            ".obsidian/bookmarks.json",
            r#"{"items": [{"type": "group", "items": [{"type": "file", "path": "note.md"}]},
                {"type": "search", "query": "tag:#a"}]}"#,
        ),
        (
            ".obsidian/types.json",
            r#"{"types": {"pages": "number", "tags": "tags", "at": "datetime"}}"#,
        ),
        (".obsidian/community-plugins.json", r#"["dataview"]"#),
        (
            ".obsidian/appearance.json",
            r##"{"cssTheme": "Dusk", "theme": "obsidian", "accentColor": "#336699",
                "textFontFamily": "Lora,Georgia", "enabledCssSnippets": ["wide"]}"##,
        ),
        (".obsidian/core-plugins.json", "damaged"),
        (
            ".obsidian/hotkeys.json",
            r#"{"app:go-back": [{"modifiers": ["Alt"], "key": "ArrowLeft"}],
                "switcher:open": [{"modifiers": ["Mod"], "key": "P"}, {"modifiers": ["Mod"], "key": "O"}],
                "graph:open": [{"modifiers": ["Mod", "Shift"], "key": "7"}],
                "global-search:open": [{"modifiers": ["Shift"], "key": "S"}],
                "editor:toggle-bold": [],
                "workspace:show-trash": [{"modifiers": ["Mod"], "key": "T"}]}"#,
        ),
        (
            ".obsidian/graph.json",
            r#"{"collapse-filter": true, "search": "path:Work", "hideUnresolved": true,
                "colorGroups": [{"query": "tag:#a", "color": {"a": 1, "rgb": 14701138}}, {}],
                "linkDistance": 120, "showArrow": "yes", "newOption": 2, "scale": 1, "close": true}"#,
        ),
    ]);
    let mine = folder(&[("Note.md", "mine")]);
    let (vault, _events) = Vault::open(mine.path()).unwrap();
    let unreadable = [
        ("Empty.canvas", &b""[..]),
        ("Damaged.canvas", b"{\"nodes\": ["),
        ("Latin.canvas", b"{\"nodes\": [], \"own\": \"caf\xe9\"}"),
    ];
    for (name, bytes) in unreadable {
        fs::write(theirs.path().join(name), bytes).unwrap();
    }
    let source = Source::read(theirs.path()).unwrap();
    assert!(source.has_config());

    let (in_place, _) = source.preferences();
    assert_eq!(in_place.bookmarks, [path("Note.md")]);
    let target = target(&vault, "In");
    let (done, preferences) = import(&source, &target).unwrap();
    let text = |name: &str| fs::read_to_string(mine.path().join("In").join(name)).unwrap();
    let board = BOARD
        .replace("Note.md", "In/Note.md")
        .replace("[[Note]]", "[[In/Note]]");
    assert_eq!(text("Board.canvas"), board);
    for (name, bytes) in unreadable {
        assert_eq!(fs::read(mine.path().join("In").join(name)).unwrap(), bytes);
    }
    let hotkeys = preferences.hotkeys.iter();
    let hotkeys: Vec<_> = hotkeys
        .map(|hotkey| (hotkey.command, hotkey.keys.to_string()))
        .collect();
    assert_eq!(
        hotkeys,
        [
            ("navigate.back", "alt+arrowleft".to_owned()),
            ("navigate.quick-finder", "mod+p".to_owned()),
        ]
    );
    assert_eq!(
        preferences.appearance,
        Appearance {
            theme: Some("Dusk".into()),
            scheme: Some(Scheme::Dark),
            accent: Some("#336699".into()),
            text_font: Some("Lora".into()),
            ..Appearance::default()
        }
    );
    assert_eq!(
        preferences.attachments,
        Some(Attachments::Folder(path("In/Files")))
    );
    assert_eq!(
        preferences.daily_notes,
        Some(DailyNotes {
            folder: path("In/Days"),
            format: "yyyy-MM-dd".into(),
            template: Some("Day".into()),
        })
    );
    let body = "# {{ note.title }}\n{{ now | date(\"dd/MM/yyyy\") }} {{ now | date(\"HHh\") }} \
                {{ other }} [[In/Note]]";
    let template = Template {
        name: "Day".into(),
        body: body.into(),
    };
    assert_eq!(preferences.templates, [template]);
    assert_eq!(preferences.bookmarks, [path("In/Note.md")]);
    assert_eq!(
        preferences.properties,
        [("pages".into(), PropertyKind::Number)]
    );
    assert_eq!(preferences.excluded, [r"/In/Old \[1\]/", "/In/draft*"]);
    assert_eq!(
        preferences.graph,
        Graph {
            search: Some("path:Work".into()),
            existing_only: Some(true),
            groups: vec![GraphGroup {
                search: "tag:#a".into(),
                color: css::Color::rgb(0xe05252),
            }],
            link_distance: Some(120.),
            ..Graph::default()
        }
    );
    let findings: Vec<_> = done
        .findings
        .iter()
        .map(|(it, count, _)| (it, count))
        .collect();
    let mut expected = [
        (Finding::CssSnippet, 1),
        (Finding::Dataview, 2),
        (Finding::DataviewFolder, 1),
        (Finding::Templater, 1),
        (Finding::Bookmark, 1),
        (Finding::PropertyType, 1),
        (Finding::DateFormat, 1),
        (Finding::Hotkey, 1),
        (Finding::HotkeyKeys, 2),
        (Finding::SecondHotkey, 1),
        (Finding::GraphOption, 3),
        (Finding::ExcludedByExpression, 1),
    ]
    .map(|(finding, count)| (finding.text(), count));
    expected.sort_unstable();
    assert_eq!(findings, expected);
}

/// The theme that Pitaya reads from a converted one, in the dark.
fn dark(theme: &obsidian::ConvertedTheme) -> theme::Resolved {
    dark_with(theme, &Map::new())
}

fn dark_with(theme: &obsidian::ConvertedTheme, choices: &theme::OptionChoices) -> theme::Resolved {
    let file = |name| {
        let mut files = theme.files.iter();
        &files.find(|(own, _)| *own == name).unwrap().1
    };
    let manifest = theme::Manifest::parse(file("pitaya.json")).unwrap();
    let environment = css::Environment {
        viewport_width: 1280.,
        viewport_height: 800.,
        color_scheme: css::ColorScheme::Dark,
        font_size: 16.,
    };
    theme::resolve_with_options(&manifest, choices, file("dark.css"), environment)
}

#[test]
fn a_theme_of_obsidian_becomes_one_of_pitaya() {
    let theirs = folder(&[
        (
            ".obsidian/themes/Dusk & Dawn/manifest.json",
            r#"{"name": "Dusk", "version": "1.2.0", "author": "Ana"}"#,
        ),
        (
            ".obsidian/themes/Dusk & Dawn/theme.css",
            ".theme-dark { --color-base-00: #101820; --color-base-100: #e0e8f0; --accent-h: 210;
                --accent-s: 50%; --accent-l: 60%; --h2-size: 2em }
            .theme-dark .markdown-rendered h1, .cm-header-1 { color: #ffcc00 }
            .nav-folder-title { color: #ffaa00 }
            .nav-folder-title:hover { color: #ffee00 }
            input[type=checkbox] { border-radius: 50% }
            body { --graph-line: #405060; --graph-node-unresolved: #808080 }
            .graph-view.color-fill-tag { color: #00ff00 }
            .graph-view.color-fill-unresolved { opacity: 50% }
            .callout { border-left: 4px solid rgb(var(--callout-color)) }
            .modal { background: linear-gradient(135deg, #202028, #102020) }
            .prompt { background: linear-gradient(white, #202028) }
            .mod-left-split .nav-files-container { background: rgb(0 0 0 / 50%) }",
        ),
        (
            ".obsidian/themes/Unreadable/theme.css",
            "body { --background-primary: #202020; --text-normal: #222222;
                --background-secondary: #ffffff }",
        ),
        (
            ".obsidian/themes/Shapes/theme.css",
            ".menu { transform: scale(2) }",
        ),
        (".obsidian/themes/Empty/readme.md", ""),
    ]);
    let themes = Source::read(theirs.path()).unwrap().themes();
    let names: Vec<_> = themes.iter().map(|theme| &*theme.name).collect();
    assert_eq!(names, ["Dusk & Dawn", "Shapes", "Unreadable"]);

    let dusk = themes[0].convert(&themes[0].id()).unwrap();
    let background = |hook| {
        let theme = dark(&dusk).theme;
        let image = theme
            .hooks
            .get(hook)?
            .properties(theme::HookState::Rest)
            .get(Longhand::BackgroundImage)?;
        Some(image.to_string())
    };
    let gradient = "linear-gradient(135deg, #202028 0%, #102020 100%)";
    assert_eq!(background(Hook::Dialog).as_deref(), Some(gradient));
    assert_eq!(background(Hook::CommandSurface), None);
    assert_eq!(dusk.id, "obsidian-dusk-dawn");
    let light = &dusk.files[0].1;
    assert!(
        !light.contains("--bg-primary:") && !light.contains("--text-primary:"),
        "{light}"
    );
    let resolved = dark(&dusk);
    assert_eq!(resolved.diagnostics, []);
    assert_eq!(&*resolved.theme.display_name, "Dusk & Dawn (Obsidian) Dark");
    let tokens = &resolved.theme.tokens;
    let color = |hex| css::Color::rgb(hex).to_string();
    assert_eq!(tokens.semantic.bg.primary.to_string(), color(0x101820));
    assert_eq!(tokens.semantic.text.primary.to_string(), color(0xe0e8f0));
    assert_eq!(tokens.semantic.accent.default.to_string(), color(0x6699cc));
    assert_eq!(tokens.heading.h1_color.to_string(), color(0xffcc00));
    assert_eq!(tokens.heading.h2_font_size.to_string(), "2em");
    let graph = &tokens.aliases;
    assert_eq!(graph.graph_line.to_string(), color(0x405060));
    assert_eq!(graph.graph_node_tag.to_string(), color(0x00ff00));
    let unresolved = css::Color::rgba(0x808080, 0.5).to_string();
    assert_eq!(graph.graph_node_unresolved.to_string(), unresolved);
    assert_eq!(graph.graph_node_focused, tokens.semantic.accent.default);

    let page = tokens.semantic.bg.primary;
    let (link, broken) = (tokens.semantic.link.default, tokens.semantic.link.broken);
    assert_eq!(link.to_string(), color(0x6699cc));
    assert!(broken.contrast(page) < link.contrast(page) && broken.contrast(page) >= 3.);
    let drawn = |hook, property| {
        let style = resolved.theme.hooks.get(hook)?;
        let value = style.properties(theme::HookState::Rest).get(property);
        value.map(ToString::to_string)
    };
    let folder = drawn(Hook::FileTreeFolder, Longhand::Color);
    assert_eq!(folder, Some(color(0xffaa00)));
    assert_ne!(drawn(Hook::FileTreeItem, Longhand::Color), folder);
    let folder = resolved.theme.hooks.get(Hook::FileTreeFolder).unwrap();
    let hover = folder.hover().unwrap().get(Longhand::Color).unwrap();
    assert_eq!(hover.to_string(), color(0xffee00));
    let corner = drawn(Hook::TaskCheckbox, Longhand::BorderTopLeftRadius);
    assert_eq!(corner.as_deref(), Some("50%"));
    let bar = drawn(Hook::Callout, Longhand::BorderLeftColor);
    assert_eq!(bar.as_deref(), Some("currentcolor"));

    let dark_css = &dusk.files[1].1;
    assert!(
        dark_css.contains("--link: var(--accent-text)"),
        "{dark_css}"
    );

    assert!(matches!(
        themes[1].convert(&themes[1].id()),
        Err(ThemeError::NothingInCommon)
    ));

    let tokens = dark(&themes[2].convert(&themes[2].id()).unwrap())
        .theme
        .tokens;
    let text = tokens.semantic.text.primary;
    for surface in [tokens.semantic.bg.primary, tokens.component.sidebar_bg] {
        assert!(text.contrast(surface) >= 3., "{text} on {surface}");
    }
}

#[test]
fn a_theme_brings_the_fonts_that_it_has_and_uses() {
    let font = Base64::encode_string(include_bytes!("../../../font_files/tests/boxes.woff2"));
    let css = format!(
        "@font-face {{ font-family: Boxes; font-weight: 300 700;
            src: url('data:font/woff2;base64,{font}') format('woff2') }}
        @font-face {{ font-family: Unused; src: url('data:font/woff2;base64,{font}') }}
        @font-face {{ font-family: Damaged; src: url('data:font/woff2;base64,d09GMg==') }}
        @font-face {{ font-family: Far; src: url('https://example.org/far.woff2') }}
        @font-face {{ font-family: Lost; src: url('../../secret.ttf') }}
        body {{ --font-text: Boxes, Far; --font-interface: Lost, Damaged }}"
    );
    let theirs = folder(&[
        (".obsidian/themes/Boxes/theme.css", &*css),
        (".obsidian/secret.ttf", "not for themes"),
    ]);
    let theme = Source::read(theirs.path()).unwrap().themes().remove(0);
    let converted = theme.convert(&theme.id()).unwrap();
    let paths: Vec<_> = converted.assets.iter().map(|(path, _)| &**path).collect();
    assert_eq!(paths, ["fonts/boxes-1.ttf"]);
    let left_out = converted.left_out_fonts.iter();
    let left_out: Vec<_> = left_out.map(|font| (&*font.family, font.reason)).collect();
    assert_eq!(
        left_out,
        [
            ("Damaged", FontReason::Broken),
            ("Far", FontReason::Online),
            ("Lost", FontReason::Missing),
        ]
    );
    assert_eq!(dark(&converted).diagnostics, []);
    let manifest = Manifest::parse(&converted.files[2].1).unwrap();
    let fonts =
        theme::ThemeFiles::named_by(&manifest, ColorScheme::Dark, &converted.files[1].1).fonts;
    let [font] = &fonts[..] else {
        panic!("{fonts:?}");
    };
    assert_eq!((&*font.family, font.file.as_str()), ("Boxes", paths[0]));
    assert_eq!(font.weight, 300.0..=700.0);
}

const OPTIONS: &str = "/* @settings
name: Dusk
id: dusk
settings:
    - { id: colors, title: Colors, type: heading, level: 1 }
    -
        id: warm
        title: Warm
        type: class-toggle
        default: true
    -
        id: own-accents
        title: Own accents
        type: class-toggle
    -
        id: Accents
        title: Accents
        type: class-select
        allowEmpty: false
        default: accent-blue
        options:
            - { label: Blue, value: accent-blue }
            - { label: Green, value: Accent_Green }
            - { label: Kanban, value: accent-kanban }
    -
        id: ground
        title: Ground
        type: variable-themed-color
        format: hsl-split
        default-light: '#ffffff'
        default-dark: '#101820'
    -
        id: size
        title: Size
        type: variable-number-slider
        default: 2
        min: 1
        max: 3
        step: 0.1
        format: em
    -
        id: kanban
        title: Kanban
        type: class-toggle
    -
        id: words
        title: Words
        type: variable-text
        default: none
*/
.theme-dark { --background-primary: hsl(var(--ground-h, 210), var(--ground-s, 33%), var(--ground-l, 9%));
    --text-normal: #e0e8f0; --h1-size: var(--size, 2em); --interactive-accent: #4466ff }
.warm.theme-dark { --text-normal: #ffe0c0 }
.own-accents.Accent_Green { --interactive-accent: #22aa44 }
.own-accents.Accent_Green:not(.warm) { --interactive-accent: #11bb33 }
.kanban .kanban-board, .accent-kanban .kanban-board { color: red }";

/// Colors and numbers that the plugin keeps, and what depends on another option.
#[test]
fn the_options_of_a_theme_come_with_what_was_chosen() {
    let choices = r##"{"dusk@@warm": false, "dusk@@own-accents": true,
        "dusk@@Accents": "Accent_Green", "dusk@@ground@@dark": "#202020", "dusk@@size": 1.5,
        "dusk@@kanban": true, "dusk@@words": "a", "other@@warm": true}"##;
    let files = |plugins| {
        folder(&[
            (".obsidian/themes/Dusk/theme.css", OPTIONS),
            (".obsidian/community-plugins.json", plugins),
            (
                ".obsidian/plugins/obsidian-style-settings/data.json",
                choices,
            ),
        ])
    };
    let convert = |theirs: &TempDir| {
        let themes = Source::read(theirs.path()).unwrap().themes();
        themes[0].convert("dusk").unwrap()
    };
    let color = |hex| css::Color::rgb(hex).to_string();
    let text = |theme: &obsidian::ConvertedTheme, choices: &theme::OptionChoices| {
        let resolved = dark_with(theme, choices);
        assert_eq!(resolved.diagnostics, []);
        let tokens = resolved.theme.tokens;
        [
            tokens.semantic.text.primary.to_string(),
            tokens.semantic.bg.primary.to_string(),
            tokens.semantic.accent.default.to_string(),
            tokens.heading.h1_font_size.to_string(),
        ]
    };

    let theme = convert(&files(r#"["obsidian-style-settings"]"#));
    let manifest = theme::Manifest::parse(&theme.files[2].1).unwrap();
    assert_eq!(manifest.option_issues, []);
    let ids: Vec<_> = manifest.options.iter().map(|it| it.id.as_str()).collect();
    assert_eq!(ids, ["warm", "own-accents", "accents", "ground", "size"]);
    assert_eq!(manifest.options[0].group.as_deref(), Some("Colors"));
    assert_eq!(theme.left_out.count, 2);
    assert_eq!(theme.left_out.chosen, 2);
    assert_eq!(
        Value::from(theme.choices.clone()),
        json!({
            "warm": false, "own-accents": true, "accents": "accent-green", "size": 1.5,
            "ground": { "dark": "#202020" },
        })
    );
    let before = [
        color(0xffe0c0),
        color(0x0f171f),
        color(0x4466ff),
        "2em".into(),
    ];
    assert_eq!(text(&theme, &Map::new()), before);
    let after = [
        color(0xe0e8f0),
        color(0x202020),
        color(0x11bb33),
        "1.5em".into(),
    ];
    assert_eq!(text(&theme, &theme.choices), after);
    let mut alone = theme.choices.clone();
    alone.remove("own-accents");
    assert_eq!(text(&theme, &alone)[2], color(0x4466ff));

    let mut warm = theme.choices.clone();
    warm.remove("warm");
    assert_eq!(text(&theme, &warm)[2], color(0x22aa44));

    let theme = convert(&files("[]"));
    assert!(theme.choices.is_empty());
    assert_eq!(text(&theme, &Map::new())[0], color(0xe0e8f0));
}

#[cfg(unix)]
#[test]
fn a_plugin_comes_without_what_is_outside_of_its_folder() {
    let theirs = folder(&[
        ("secret.txt", "secret"),
        (".obsidian/community-plugins.json", r#"["clock"]"#),
        (
            ".obsidian/plugins/clock-dev/manifest.json",
            r#"{"id": "clock", "name": "Clock", "version": "1.0.0"}"#,
        ),
        (".obsidian/plugins/clock-dev/main.js", "code"),
        (".obsidian/plugins/clock-dev/data.json", "{}"),
        (".obsidian/plugins/clock-dev/parts/part.js", "part"),
        (".obsidian/plugins/clock-dev/.env", "secret"),
        (
            ".obsidian/plugins/escape/manifest.json",
            r#"{"id": "../../escape", "name": "Escape", "version": "1.0.0"}"#,
        ),
        (".obsidian/plugins/escape/main.js", "code"),
        (
            ".obsidian/plugins/linked/manifest.json",
            r#"{"id": "linked", "name": "Linked", "version": "1.0.0"}"#,
        ),
    ]);
    let secret = theirs.path().join("secret.txt");
    let plugins = theirs.path().join(".obsidian/plugins");
    let link = |place: &str| std::os::unix::fs::symlink(&secret, plugins.join(place)).unwrap();
    link("clock-dev/linked.txt");
    link("linked/main.js");
    std::os::unix::fs::symlink(plugins.join("clock-dev"), plugins.join("again")).unwrap();

    let found = Source::read(theirs.path()).unwrap().plugins();
    let found: Vec<_> = found.iter().collect();
    let [clock, linked] = &*found else {
        panic!("{found:?}")
    };
    assert_eq!((&*clock.id, clock.was_on), ("clock", true));
    assert_eq!(clock.trial(), Trial::NotTried);
    assert_eq!((clock.has_code(), linked.has_code()), (true, false));

    let target = tempfile::tempdir().unwrap();
    clock.copy_to(target.path()).unwrap();
    let mut names: Vec<_> = fs::read_dir(target.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort_unstable();
    assert_eq!(names, ["data.json", "main.js", "manifest.json", "parts"]);

    let target = tempfile::tempdir().unwrap();
    let refused = linked.copy_to(target.path());
    assert!(matches!(refused, Err(PluginError::NoCode)), "{refused:?}");
}
