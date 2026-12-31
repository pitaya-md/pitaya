use pretty_assertions::assert_eq;

use super::*;

/// The way that published plugins find the class.
const FIELD: &str = r#"onload() {
    const { keymap, EditorView, placeholder } = require('@codemirror/view');
    const { Prec } = require('@codemirror/state');
    const embed = this.app.embedRegistry.embedByExtension.md(
        { app: this.app, containerEl: createDiv(), state: {} }, null, '');
    embed.load();
    embed.editable = true;
    embed.showEditor();
    const Base = Object.getPrototypeOf(Object.getPrototypeOf(embed.editMode)).constructor;
    embed.unload();
    const seen = [];
    class Field extends Base {
        onUpdate(update, changed) { super.onUpdate(update, changed); if (changed) seen.push(this.editor.getValue()) }
        buildLocalExtensions() {
            const own = super.buildLocalExtensions();
            own.push(placeholder('A card'));
            own.push(EditorView.domEventHandlers({ focus: () => { seen.push('focus') } }));
            own.push(Prec.highest(keymap.of([{ key: 'Enter', run: (cm) => {
                seen.push(`enter ${cm.state.doc.toString()}`); return true;
            } }])));
            return own;
        }
    }
    const parent = document.body.createDiv();
    const field = this.addChild(new Field(this.app, parent, { app: this.app }));
    field.set('one');
    const input = parent.querySelector('textarea');
    const check = (what, value, expected) => {
        if (value !== expected) throw new Error(`${what}: ${value}`);
    };
    check('text', input.value, 'one');
    check('placeholder', input.placeholder, 'A card');
    field.cm.focus();
    check('focus', field.cm.hasFocus, true);
    input.value = 'one two';
    input.dispatchEvent(new Event('input'));
    check('typed', field.cm.state.doc.toString(), 'one two');
    const enter = new KeyboardEvent('keydown', { key: 'Enter', cancelable: true });
    input.dispatchEvent(enter);
    check('enter', enter.defaultPrevented, true);
    field.editor.replaceRange('- three', { line: 0, ch: 0 }, { line: 0, ch: 7 });
    field.editor.setCursor({ line: 0, ch: 7 });
    field.editor.newlineAndIndentContinueMarkdownList();
    check('list', input.value, '- three\n- ');
    check('caret', input.selectionStart, 10);
    field.editor.undo();
    check('undo', input.value, '- three');
    check('seen', seen.slice(0, 3).join(), 'focus,one two,enter one two');
    this.removeChild(field);
    check('gone', parent.childNodes.length, 0);
}"#;

#[test]
fn a_plugin_has_a_field_for_markdown_of_its_own() {
    let host = vault();
    let plugin = obsidian(&host, FIELD);
    plugin.disable().wait_blocking().unwrap();
    let failures: Vec<_> = host
        .take_events()
        .into_iter()
        .filter(|event| matches!(event, PluginEvent::Failed(_)))
        .collect();
    assert_eq!(failures, []);
}
