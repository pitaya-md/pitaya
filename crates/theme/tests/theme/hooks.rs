use css::Longhand;
use pretty_assertions::assert_eq;
use theme::{Hook, HookState, Theme};

use crate::{reports, resolve_light};

fn value(theme: &Theme, hook: Hook, state: HookState, longhand: Longhand) -> Option<String> {
    let style = theme.hooks.get(hook)?;
    let value = style.properties(state).get(longhand)?;
    Some(value.to_string())
}

#[test]
fn styles_documented_hooks() {
    let resolved = resolve_light(
        "body.theme-quiet-light { --accent: #af3a03 }
        body.theme-quiet-light [data-popup-surface] {
            border: 1px solid color-mix(in srgb, var(--accent) 18%, transparent);
        }
        .tab-trigger[data-state='active'], .file-tree-item.active { color: var(--accent) }
        .markdown-surface :where(code):not(pre code) { padding: 0 0.5em }
        [data-slot='dialog-content'] { border-radius: 4px }",
    );
    assert_eq!(reports(&resolved), [""; 0]);
    let rest = |hook, longhand| value(&resolved.theme, hook, HookState::Rest, longhand);
    let border = Some("rgba(175, 58, 3, 0.18)".to_owned());
    for popup in [Hook::PopupSurface, Hook::DropdownMenu, Hook::Popover] {
        assert_eq!(rest(popup, Longhand::BorderTopColor), border);
    }
    assert_eq!(rest(Hook::HoverCard, Longhand::BorderTopColor), None);
    let accent = Some("#af3a03".to_owned());
    assert_eq!(rest(Hook::ActiveTabTrigger, Longhand::Color), accent);
    assert_eq!(rest(Hook::ActiveFileTreeItem, Longhand::Color), accent);
    assert_eq!(rest(Hook::TabTrigger, Longhand::Color), None);
    assert_eq!(rest(Hook::CodeBlockCode, Longhand::PaddingLeft), None);
    assert_eq!(
        rest(Hook::CommandSurface, Longhand::BorderTopLeftRadius),
        Some("4px".into())
    );
}

#[test]
fn reports_selectors_that_are_not_hooks() {
    let resolved = resolve_light(
        ".app-main, .private-name { color: red }
        .markdown-surface h2:first-child { color: red }
        body.theme-ink { --accent: red }
        @media (max-width: 10px) { .elsewhere { color: red } }",
    );
    assert_eq!(
        reports(&resolved),
        [
            "light.css:1:12: `.private-name` matches none of the public hooks",
            "light.css:2:9: `.markdown-surface h2:first-child` matches none of the public hooks",
            "light.css:3:9: `body.theme-ink` matches none of the public hooks",
        ]
    );
}
