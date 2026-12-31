use gpui::TestAppContext;
use markdown_ui::actions::{FoldAll, UnfoldAll};
use plugin_host::PluginKind;
use plugin_ui::PluginPackage;
use pretty_assertions::assert_eq;
use test_window::{TestWindow, vault_path};

use crate::support::{init, plugins, start, wait_until};

const NOTE: &str = "Start\n\n:::spoiler\nhidden\n:::\n\nEnd";

fn package(id: &str, provider: &str) -> PluginPackage {
    let manifest = format!(
        r#"{{"id": "{id}", "name": "{id}", "version": "1.0.0", "permissions": ["vault:read"]}}"#
    );
    PluginPackage {
        kind: PluginKind::Pitaya,
        source: format!(
            "const {{ definePlugin }} = require('@pitaya.md/api');
            module.exports.default = definePlugin({{
                manifest: {manifest},
                contributes: {{ foldProviders: [{provider}] }},
            }});"
        ),
        manifest: serde_json::from_str(&manifest).unwrap(),
        styles: None,
        folder: vault_path(&format!(".pitaya/plugins/{id}")),
    }
}

/// What is folded after folding everything.
fn folded(window: &TestWindow, cx: &mut TestAppContext) -> Vec<(usize, usize)> {
    window.act(UnfoldAll, cx);
    window.act(FoldAll, cx);
    now_folded(window, cx)
}

fn now_folded(window: &TestWindow, cx: &mut TestAppContext) -> Vec<(usize, usize)> {
    window.workspace(cx).read_with(cx, |workspace, cx| {
        let note = workspace.pane().read(cx).active_note().unwrap();
        let folds = note.read(cx).editor().read(cx).folded_ranges();
        folds.iter().map(|fold| (fold.start, fold.end)).collect()
    })
}

#[gpui::test]
fn a_pitaya_plugin_folds_lines_of_a_note(cx: &mut TestAppContext) {
    let window = TestWindow::new(&[("Note.md", NOTE)], init, cx);
    window.open_note("Note.md", cx);
    let spoilers = "{ id: 'broken', priority: 1, getFoldRange() { throw new Error('no') } },
        { id: 'spoilers', getFoldRange({ filePath, lineNumber, lineText, lineCount, getLine }) {
            if (filePath !== 'Note.md' || lineText !== ':::spoiler') return null;
            for (let line = lineNumber + 1; line <= lineCount; line++) {
                if (getLine(line) === ':::') return { toLine: line };
            }
            return null;
        } }";
    let id = start(&window, package("spoilers", spoilers), cx);
    wait_until("the block can be folded", cx, |cx| {
        folded(&window, cx) == [(17, 28)]
    });

    window.typed("ab", cx);
    assert_eq!(now_folded(&window, cx), [(19, 30)]);
    assert_eq!(folded(&window, cx), [(19, 30)]);

    plugins(&window, cx).update(cx, |plugins, cx| plugins.stop(&id, cx));
    wait_until("the block opens", cx, |cx| {
        now_folded(&window, cx).is_empty()
    });
}
