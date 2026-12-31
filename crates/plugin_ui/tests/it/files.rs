use gpui::{App, TestAppContext};
use live_index::LiveIndex;
use plugin_host::PluginKind;
use plugin_ui::PluginPackage;
use pretty_assertions::assert_eq;
use test_window::{TestWindow, vault_path};

use crate::support::{init, plugin, start, wait_until};

const TIDY: &str = "
const { vault } = this.app
this.app.workspace.onLayoutReady(async () => {
    await vault.rename(vault.getFileByPath('Draft.md'), 'Plan.md')
    await vault.delete(vault.getFileByPath('Old.md'))
    await vault.create('Report.md', vault.getFiles().map((file) => file.path).sort().join())
})";

#[gpui::test]
fn a_plugin_renames_an_open_note_and_deletes_another(cx: &mut TestAppContext) {
    let files = [("Draft.md", "Draft\n"), ("Old.md", "Old\n")];
    let window = TestWindow::new(&files, init, cx);
    window.open_note("Draft.md", cx);
    window.typed("First ", cx);

    start(&window, plugin("tidy", TIDY), cx);
    wait_until("the plugin is done", cx, |_| {
        window.on_disk("Report.md").is_some()
    });
    assert_eq!(window.on_disk("Report.md").as_deref(), Some("Plan.md"));
    assert_eq!(window.on_disk("Old.md"), None);

    window.typed("good ", cx);
    wait_until("the open note is saved under its new name", cx, |_| {
        window.on_disk("Plan.md").as_deref() == Some("First good Draft\n")
    });
    assert_eq!(window.on_disk("Draft.md"), None);
}

const FILL: &str = "
const { vault, workspace } = this.app
workspace.onLayoutReady(async () => {
    const note = await vault.create('New.md', '---\\ntags: [book]\\n---\\nPages: ')
    await workspace.getLeaf(true).openFile(note)
    const { editor, metadataEditor } = workspace.activeEditor
    metadataEditor.insertProperties({ tags: ['new'], author: 'Herbert' })
    editor.setCursor(editor.lastLine(), 7)
    editor.replaceSelection('412')
})";

#[gpui::test]
fn a_plugin_edits_a_note_as_soon_as_it_opened_it(cx: &mut TestAppContext) {
    let window = TestWindow::new(&[("Old.md", "Old\n")], init, cx);
    window.open_note("Old.md", cx);
    start(&window, plugin("fill", FILL), cx);
    wait_until("the new note is filled", cx, |_| {
        window.on_disk("New.md").as_deref()
            == Some("---\ntags: [ book, new ]\nauthor: Herbert\n---\nPages: 412")
    });
    assert_eq!(window.on_disk("Old.md").as_deref(), Some("Old\n"));
}

const RACE: &str = "
const { vault, workspace } = this.app
workspace.onLayoutReady(async () => {
    const { editor, file } = workspace.activeEditor
    editor.getLine(2)
    await vault.process(file, (text) => 'First, ' + text)
    editor.setLine(2, 'three')
})";

#[gpui::test]
fn an_edit_finds_its_place_after_the_note_changed_elsewhere(cx: &mut TestAppContext) {
    let window = TestWindow::new(&[("Note.md", "1\n2\n3\n")], init, cx);
    window.open_note("Note.md", cx);
    start(&window, plugin("race", RACE), cx);
    wait_until("both changes are in the note", cx, |_| {
        window.on_disk("Note.md").as_deref() == Some("First, 1\n2\nthree\n")
    });
}

const VIEW: &str = "
this.app.workspace.onLayoutReady(async () => {
    const { editor } = this.app.workspace.activeEditor
    const { cm } = editor
    editor.replaceRange('zero ', { line: 0, ch: 0 })
    cm.dispatch({
        changes: [
            { from: 5, insert: 'a long start ' },
            { from: 9, to: 12, insert: '2' },
            { from: 13, insert: 'x' },
        ],
        selection: { anchor: 18 },
    })
    editor.replaceSelection('|')
    await this.app.vault.create('Seen.md', cm.state.doc.toString())
})";

#[gpui::test]
fn a_plugin_changes_several_places_through_the_view_of_the_note(cx: &mut TestAppContext) {
    let window = TestWindow::new(&[("Note.md", "one two three\n")], init, cx);
    window.open_note("Note.md", cx);
    start(&window, plugin("view", VIEW), cx);
    wait_until("the plugin is done", cx, |_| {
        window.on_disk("Seen.md").is_some()
            && window.on_disk("Note.md") == window.on_disk("Seen.md")
    });
    assert_eq!(
        window.on_disk("Note.md").as_deref(),
        Some("zero a long start |one 2 xthree\n")
    );
}

const HOOKS: &str = "
const { adapter } = this.app.vault
const refused = []
const tries = {
    write: () => adapter.write('.git/hooks/post-commit', 'x'),
    other: () => adapter.write('code/.GIT/config', 'x'),
    pointer: () => adapter.write('.git', 'gitdir: elsewhere'),
    become: () => adapter.rename('made', 'made/.git'),
    carry: () => adapter.rename('code', 'moved'),
    remove: () => adapter.rmdir('code', true),
    index: () => adapter.write('.git/index', 'x'),
}
this.app.workspace.onLayoutReady(async () => {
    for (const [name, run] of Object.entries(tries)) {
        await run().catch((error) => refused.push(`${name} ${error.message.includes('git runs')}`))
    }
    await adapter.write('Refused.md', refused.join())
})";

#[gpui::test]
fn a_plugin_cannot_change_what_git_runs(cx: &mut TestAppContext) {
    let files = [
        ("made/hooks/post-commit", "x"),
        ("code/.git/hooks/post-commit", "x"),
    ];
    let window = TestWindow::new(&files, init, cx);
    start(&window, plugin("hooks", HOOKS), cx);
    wait_until("the plugin is done", cx, |_| {
        window.on_disk("Refused.md").is_some()
    });
    assert_eq!(
        window.on_disk("Refused.md").as_deref(),
        Some("write true,other true,pointer true,become true,carry true,remove true")
    );
    assert_eq!(window.on_disk(".git/index").as_deref(), Some("x"));
}

const LINKS: &str = "
const { fileManager, metadataCache, vault, workspace } = this.app
workspace.onLayoutReady(async () => {
    const name = (link, source) => metadataCache.getFirstLinkpathDest(link, source)?.path
    const file = (path) => vault.getFileByPath(path)
    await vault.adapter.write('Links.txt', [
        name('Plan', 'work/Start.md'),
        name('Nothing', 'work/Start.md'),
        fileManager.generateMarkdownLink(file('home/Plan.md'), 'work/Start.md'),
        fileManager.generateMarkdownLink(file('work/Start.md'), 'home/Plan.md'),
    ].join())
})";

/// The app and a plugin agree on where a link leads.
#[gpui::test]
fn links_follow_the_rules_of_the_app(cx: &mut TestAppContext) {
    let files = [
        ("work/Start.md", "[[Plan]]"),
        ("work/Plan.md", "work"),
        ("home/Plan.md", "home"),
    ];
    let window = TestWindow::new(&files, init, cx);
    let vault = window.update(cx, |workspace, _, _| workspace.vault().clone());
    wait_until("the links are known", cx, |cx| {
        cx.update(|cx| {
            let index = LiveIndex::of(&vault, cx);
            index.read(cx).snapshot().is_some()
        })
    });
    start(&window, plugin("links", LINKS), cx);
    wait_until("the plugin is done", cx, |_| {
        window.on_disk("Links.txt").is_some()
    });
    let expected = cx.update(|cx| {
        let index = LiveIndex::of(&vault, cx);
        let index = index.read(cx).snapshot().unwrap().clone();
        let source = vault_path("work/Start.md");
        let plan = index.follow_wiki_link("Plan", &source).unwrap().to_string();
        let text = |path| index.link_text(&vault_path(path)).unwrap();
        format!(
            "{plan},,[[{}]],[[{}]]",
            text("home/Plan.md"),
            text("work/Start.md")
        )
    });
    assert_eq!(window.on_disk("Links.txt"), Some(expected));
}

const RENAMES: &str = "
const { fileManager, vault, workspace } = this.app
workspace.onLayoutReady(async () => {
    const rename = (from, to) => fileManager.renameFile(vault.getFileByPath(from), to).then(() => 'yes', () => 'no')
    const results = await Promise.all([rename('Plan.md', 'Goals.md'), rename('Lone.md', 'Taken.md')])
    await vault.adapter.write('Renamed.txt', results.join())
})";

#[gpui::test]
fn links_follow_a_file_that_a_plugin_renames(cx: &mut TestAppContext) {
    let files = [
        ("Plan.md", "Plan\n"),
        ("Start.md", "See [[Plan]].\n"),
        ("Lone.md", "Lone\n"),
        ("Taken.md", "Taken\n"),
    ];
    let add = |cx: &mut App| {
        init(cx);
        link_rename::init(cx).unwrap();
    };
    let window = TestWindow::new(&files, add, cx);
    start(&window, plugin("renames", RENAMES), cx);
    wait_until("the app asks about the link", cx, |cx| {
        cx.has_pending_prompt()
    });
    cx.simulate_prompt_answer("Update Links");
    wait_until("the plugin is done", cx, |_| {
        window.on_disk("Renamed.txt").is_some()
    });
    assert_eq!(window.on_disk("Renamed.txt").as_deref(), Some("yes,no"));
    assert_eq!(
        window.on_disk("Start.md").as_deref(),
        Some("See [[Goals]].\n")
    );
    assert_eq!(window.on_disk("Taken.md").as_deref(), Some("Taken\n"));
}

const TIMES: &str = "
const { vault } = this.app
this.app.workspace.onLayoutReady(async () => {
    await vault.adapter.write('Old.md', 'same', { mtime: 1000000000000 })
    await vault.create('New.md', 'new', { mtime: 1100000000000 })
    await vault.modify(vault.getFileByPath('Changed.md'), 'after', { mtime: 1200000000000 })
    const times = await Promise.all(['Old.md', 'New.md', 'Changed.md'].map((path) => vault.adapter.stat(path)))
    await vault.create('Times.txt', times.map(({ mtime }) => mtime / 1e11).join())
})";

#[gpui::test]
fn files_keep_the_times_that_a_plugin_gives_them(cx: &mut TestAppContext) {
    let files = [("Old.md", "same"), ("Changed.md", "before")];
    let window = TestWindow::new(&files, init, cx);
    start(&window, plugin("times", TIMES), cx);
    wait_until("the plugin is done", cx, |_| {
        window.on_disk("Times.txt").is_some()
    });
    assert_eq!(window.on_disk("Times.txt").as_deref(), Some("10,11,12"));
    assert_eq!(window.on_disk("Changed.md").as_deref(), Some("after"));
}

const REPEATS: &str = "
const { vault } = this.app
this.app.workspace.onLayoutReady(async () => {
    const file = vault.getFileByPath('Days.md')
    await vault.modify(file, '- [ ] a', { mtime: 1200000000000 })
    await vault.adapter.copy('Days.md', 'Ready.txt')
    while (!vault.getFileByPath('Go.md')) await new Promise((done) => setTimeout(done, 5))
    await vault.modify(file, '- [x] a', { mtime: 1200000000000 })
    const { mtime } = await vault.adapter.stat('Days.md')
    await vault.create('Times.txt', String(mtime))
})";

#[gpui::test]
fn new_text_shows_in_the_time_even_when_a_plugin_repeats_it(cx: &mut TestAppContext) {
    let window = TestWindow::new(&[("Days.md", "before")], init, cx);
    let stamp = |cx: &mut TestAppContext| {
        let vault = window.vault(cx);
        let vault = vault.read_with(cx, |vault, _| vault.vault().clone());
        let stamp = *vault.stat(&vault_path("Days.md")).unwrap().stamp().unwrap();
        (stamp.size, stamp.modified)
    };
    start(&window, plugin("repeats", REPEATS), cx);
    wait_until("the first text is there", cx, |_| {
        window.on_disk("Ready.txt").is_some()
    });
    let first = stamp(cx);
    window.write_outside("Go.md", "", cx);
    wait_until("the plugin is done", cx, |_| {
        window.on_disk("Times.txt").is_some()
    });
    let second = stamp(cx);
    assert_eq!(window.on_disk("Days.md").as_deref(), Some("- [x] a"));
    assert_eq!(
        window.on_disk("Times.txt").as_deref(),
        Some("1200000000000")
    );
    assert_eq!(first.0, second.0);
    assert_ne!(first.1, second.1);
}

const BOOKMARKS: &str = "const { definePlugin } = require('@pitaya.md/api');
module.exports.default = definePlugin({
    manifest: { id: 'marks', name: 'Marks', version: '1.0.0', permissions: PERMISSIONS },
    activation: 'startup',
    async activate({ bookmarks, vault }) {
        const heard = []
        bookmarks.onChange((all) => heard.push(all.length))
        const { bookmark } = await bookmarks.toggle('Plan.md')
        const failed = await bookmarks.add('Nothing.md').then(() => 'added', () => 'refused')
        const listed = bookmarks.isBookmarked('Plan.md') && bookmark.addedAt > 0
        while (!heard.includes(1)) await new Promise((done) => setTimeout(done, 5))
        await vault.writeFile('Marks.md', `${listed} ${failed}`)
    },
})";

#[gpui::test]
fn a_plugin_bookmarks_a_note_in_the_list_of_the_app(cx: &mut TestAppContext) {
    let permissions = r#"["bookmarks:read", "bookmarks:write", "vault:read", "vault:write"]"#;
    let manifest = format!(
        r#"{{"id": "marks", "name": "Marks", "version": "1.0.0", "permissions": {permissions}}}"#
    );
    let package = PluginPackage {
        kind: PluginKind::Pitaya,
        folder: vault_path(".pitaya/plugins/marks"),
        manifest: serde_json::from_str(&manifest).unwrap(),
        source: BOOKMARKS.replace("PERMISSIONS", permissions),
        styles: None,
    };
    let window = TestWindow::new(&[("Plan.md", "Plan")], init, cx);
    start(&window, package, cx);
    wait_until("the plugin is done", cx, |_| {
        window.on_disk("Marks.md").is_some()
    });
    assert_eq!(window.on_disk("Marks.md").as_deref(), Some("true refused"));
    let bookmarks = window.on_disk(".pitaya/bookmarks.json").unwrap();
    assert!(bookmarks.contains("Plan.md") && !bookmarks.contains("Nothing.md"));
}
