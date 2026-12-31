use pretty_assertions::assert_eq;
use serde_json::{Value, json};

use super::*;

/// Runs `body`, which fills `seen`, and answers what it held.
pub(super) fn observe(host: &Arc<MemoryHost>, body: &str) -> Value {
    obsidian(
        host,
        &format!(
            "async onload() {{
                const {{ app }} = this;
                const seen = {{}};
                {body}
                await app.vault.adapter.write('Seen.json', JSON.stringify(seen));
            }}"
        ),
    );
    serde_json::from_str(&host.file("Seen.json").unwrap()).unwrap()
}

pub(super) fn missing(host: &MemoryHost) -> Vec<String> {
    let events = host.take_events().into_iter();
    events
        .filter_map(|event| match event {
            PluginEvent::MissingApi { name } => Some(name),
            _ => None,
        })
        .collect()
}

#[test]
fn files_layout_and_hotkeys_follow_the_plugins_own_work() {
    let host = vault();
    let seen = observe(
        &host,
        "class Own extends obsidian.ItemView {
             title = 'Before';
             getViewType() { return 'own'; }
             getDisplayText() { return this.title; }
             getState() { return { kept: true }; }
         }
         this.registerView('own', (leaf) => new Own(leaf));
         const leaf = app.workspace.getLeaf(true);
         await leaf.setViewState({ type: 'own', active: true });
         const first = leaf.view;
         first.title = 'After';
         leaf.updateHeader();
         const pane = app.workspace.getLayout().main.children.at(-1);
         seen.pane = [pane.type, pane.state.type, pane.state.title, pane.state.state.kept];
         seen.windows = app.workspace.floatingSplit.children.length;
         await leaf.rebuildView();
         seen.rebuilt = leaf.view !== first && leaf.view instanceof Own;

         const other = app.vault.getFolderByPath('Folder');
         seen.created = [
             (await app.fileManager.createNewMarkdownFile(other, 'Plan', 'text')).path,
             (await app.fileManager.createNewMarkdownFile(other, 'Plan')).path,
             (await app.fileManager.createNewFile('Folder', 'data', 'json', '{}')).path,
         ];

         const command = this.addCommand({ id: 'save', name: 'Save', callback() {} });
         app.hotkeyManager.addDefaultHotkeys(command.id, [{ modifiers: ['Mod'], key: 's' }]);
         seen.hotkeys = app.hotkeyManager.getDefaultHotkeys(command.id);

         const outer = createDiv();
         outer.addEventListener('ping', () => { seen.during = window.event?.type; });
         outer.dispatchEvent(new Event('ping'));
         seen.after = typeof window.event;",
    );
    assert_eq!(
        seen,
        json!({
            "pane": ["leaf", "own", "After", true],
            "windows": 0,
            "rebuilt": true,
            "created": ["Folder/Plan.md", "Folder/Plan 1.md", "Folder/data.json"],
            "hotkeys": [{ "modifiers": ["Mod"], "key": "s" }],
            "during": "ping",
            "after": "undefined",
        })
    );
    let events = host.take_events();
    let titles = events.iter().filter_map(|event| match event {
        PluginEvent::LeafOpened(leaf) => Some(&*leaf.title),
        _ => None,
    });
    assert_eq!(titles.collect::<Vec<_>>(), ["Before", "After", "Before"]);
    let hotkeys = events.iter().filter_map(|event| match event {
        PluginEvent::CommandAdded(command) => Some(command.hotkeys.len()),
        _ => None,
    });
    assert_eq!(hotkeys.collect::<Vec<_>>(), [0, 1]);
}

#[test]
fn members_that_plugins_reach_for_without_asking_exist() {
    let host = vault();
    let seen = observe(
        &host,
        "const renderer = obsidian.MarkdownPreviewRenderer;
         this.registerMarkdownCodeBlockProcessor('shout', (source) => source);
         seen.languages = Object.keys(renderer.codeBlockPostProcessors);
         renderer.unregisterCodeBlockPostProcessor('shout');
         seen.after = Object.keys(renderer.codeBlockPostProcessors);
         seen.toolbar = app.vault.getConfig('mobileToolbarCommands');
         await app.vault.create('Old.md', 'x', { ctime: 5, mtime: 7.4 });
         await app.vault.adapter.write('Old.md', 'y', { mtime: 9 });
         const { ctime, mtime } = await app.vault.adapter.stat('Old.md');
         seen.times = [ctime, mtime, app.workspace.getLeaf().__v_isRef ?? null];
         const defs = document.createElementNS('http://www.w3.org/2000/svg', 'defs');
         seen.defs = [defs instanceof SVGDefsElement, defs instanceof SVGGraphicsElement, defs.constructor.name];
         seen.text = i18next.t('dialogue.button-continue');",
    );
    assert_eq!(
        seen,
        json!({
            "languages": ["shout"],
            "after": [],
            "toolbar": [],
            "times": [5, 9, null],
            "defs": [true, true, "SVGDefsElement"],
            "text": "dialogue.button-continue",
        })
    );
    assert_eq!(
        missing(&host),
        [
            "Vault.getConfig(\"mobileToolbarCommands\")",
            "i18next.t(\"dialogue.button-continue\") (a text of the application)",
        ]
    );
}
