use std::{fs, path::PathBuf, sync::Arc, thread, time::Duration};

use dom_view::DomView;
use gpui::{
    AnyWindowHandle, App, Bounds, Entity, Global, Modifiers, MouseButton, Pixels, TestAppContext,
    VisualTestContext,
};
use plugin_host::{Manifest, PluginId, PluginKind, dom::NodeKind};
use plugin_ui::{PluginPackage, PluginState, Plugins, SecretKeeper};
use secrets::MemorySecrets;
use settings_ui::DeviceConfig;
use tempfile::TempDir;
use test_window::{TestWindow, vault_path};

/// How long a test waits for the threads of plugins.
const PATIENCE: Duration = Duration::from_secs(20);
const STEP: Duration = Duration::from_millis(10);

/// A published plugin from the cache of tools/obsidian-corpus, which is not part of the
/// repository. Tests that need one are ignored, and fail when the cache does not have it.
pub fn published(id: &str) -> PluginPackage {
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tools/obsidian-corpus/cache")
        .join(id);
    let source = fs::read_to_string(folder.join("main.js"))
        .unwrap_or_else(|_| panic!("{id} is not in the cache of tools/obsidian-corpus"));
    let manifest = fs::read_to_string(folder.join("manifest.json")).unwrap();
    let manifest: Manifest = serde_json::from_str(&manifest).unwrap();
    PluginPackage {
        kind: PluginKind::Obsidian,
        folder: vault_path(&format!(".obsidian/plugins/{}", manifest.id)),
        manifest,
        source,
        styles: fs::read_to_string(folder.join("styles.css")).ok(),
    }
}

/// A plugin whose `onload` runs `code`.
pub fn plugin(id: &str, code: &str) -> PluginPackage {
    let manifest = format!(r#"{{"id": "{id}", "name": "{id}", "version": "1.0.0"}}"#);
    PluginPackage {
        kind: PluginKind::Obsidian,
        folder: vault_path(&format!(".obsidian/plugins/{id}")),
        manifest: serde_json::from_str(&manifest).unwrap(),
        source: format!(
            "module.exports = class extends require('obsidian').Plugin {{ onload() {{ {code} }} }}"
        ),
        styles: None,
    }
}

struct DeviceFolder(
    #[expect(dead_code, reason = "it stays on the disk as long as the app")] TempDir,
);

impl Global for DeviceFolder {}

/// Adds plugins to the app of a test, with settings of its own for the device.
pub fn init(cx: &mut App) {
    settings_ui::init(cx);
    let device = tempfile::tempdir().unwrap();
    DeviceConfig::init(device.path(), cx);
    cx.set_global(DeviceFolder(device));
    live_index::init(cx);
    cx.set_global(SecretKeeper(Arc::new(MemorySecrets::default())));
    plugin_ui::init(cx).unwrap();
}

/// Lets the app and the threads of plugins work until `is_done`.
pub fn wait_until(
    what: &str,
    cx: &mut TestAppContext,
    mut is_done: impl FnMut(&mut TestAppContext) -> bool,
) {
    let steps = PATIENCE.as_millis() / STEP.as_millis();
    for _ in 0..steps {
        cx.run_until_parked();
        if is_done(cx) {
            return;
        }
        cx.executor().advance_clock(STEP);
        thread::sleep(STEP);
    }
    panic!("waited in vain until {what}");
}

pub fn start(window: &TestWindow, package: PluginPackage, cx: &mut TestAppContext) -> PluginId {
    let id = package.manifest.id.clone();
    let plugins = plugins(window, cx);
    plugins.update(cx, |plugins, cx| plugins.start(package, cx));
    wait_until("the plugin runs", cx, |cx| {
        plugins.read_with(cx, |plugins, _| match plugins.state(&id) {
            Some(PluginState::Running) => true,
            Some(PluginState::Failed(reason)) => panic!("{id} failed: {reason}"),
            Some(PluginState::Starting) | None => false,
        })
    });
    id
}

pub fn plugins(window: &TestWindow, cx: &mut TestAppContext) -> Entity<Plugins> {
    let vault = window.vault(cx);
    cx.update(|cx| Plugins::of(&vault, cx))
}

/// What plugins draw, after a frame of the window at `handle`.
fn views(
    handle: AnyWindowHandle,
    window: &TestWindow,
    cx: &mut TestAppContext,
) -> Vec<Entity<DomView>> {
    let mut visual = VisualTestContext::from_window(handle, cx);
    visual.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
    let plugins = plugins(window, cx);
    plugins.read_with(cx, |plugins, _| plugins.shown_views().collect())
}

/// The text of every block that plugins draw in the notes on the screen.
pub fn drawn(window: &TestWindow, cx: &mut TestAppContext) -> Vec<String> {
    let views = views(window.shell.into(), window, cx);
    let texts = views
        .iter()
        .map(|view| view.read_with(cx, |view, _| view.text()));
    texts.collect()
}

/// Waits until plugins replace nothing for a moment. Some draw their blocks several times when they
/// start, and a click on an element that is being replaced is lost.
pub fn wait_until_still(window: &TestWindow, cx: &mut TestAppContext) {
    let mut before = Vec::new();
    let mut still = 0;
    wait_until("plugins have drawn", cx, |cx| {
        let mut nodes = Vec::new();
        for view in views(window.shell.into(), window, cx) {
            view.read_with(cx, |view, cx| {
                let document = view.document().read(cx).document();
                nodes.extend(document.descendants(view.root()).map(|(id, _)| id));
            });
        }
        still = if nodes == before { still + 1 } else { 0 };
        before = nodes;
        still == 30
    });
}

/// Clicks the first element with this tag, or `tag.class`, and text in what plugins draw.
pub fn click(element: &str, text: &str, window: &TestWindow, cx: &mut TestAppContext) {
    click_in(window.shell.into(), element, text, window, cx);
}

/// As [`click`], in another window of the app.
pub fn click_in(
    handle: AnyWindowHandle,
    element: &str,
    text: &str,
    window: &TestWindow,
    cx: &mut TestAppContext,
) {
    let place = place_in(handle, element, text, window, cx);
    let mut visual = VisualTestContext::from_window(handle, cx);
    visual.simulate_mouse_move(place.center(), None, Modifiers::none());
    visual.simulate_click(place.center(), Modifiers::none());
    cx.run_until_parked();
}

fn place_in(
    handle: AnyWindowHandle,
    element: &str,
    text: &str,
    window: &TestWindow,
    cx: &mut TestAppContext,
) -> Bounds<Pixels> {
    let (tag, class) = element.split_once('.').unwrap_or((element, ""));
    views(handle, window, cx)
        .iter()
        .find_map(|view| view.read_with(cx, |view, cx| place_of(view, tag, class, text, cx)))
        .unwrap_or_else(|| panic!("no <{element}> with \"{text}\" is drawn"))
}

fn place_of(
    view: &DomView,
    tag: &str,
    class: &str,
    text: &str,
    cx: &App,
) -> Option<Bounds<Pixels>> {
    let document = view.document().read(cx).document();
    let mut nodes = document.descendants(view.root());
    let (node, _) = nodes.find(|(id, node)| match &node.kind {
        NodeKind::Element(element) => {
            *element.tag == *tag
                && (class.is_empty() || element.classes().any(|own| own == class))
                && document.text_content(*id).trim() == text
        }
        NodeKind::Text(_) => false,
    })?;
    view.bounds_of(node).filter(|bounds| !bounds.is_empty())
}

/// Drags one element onto another, each named as in [`click`]. The hand waits until the plugin
/// marks something on the screen with the class `carries`, and then goes on to the target.
pub fn drag(
    from: (&str, &str),
    to: (&str, &str),
    carries: &str,
    window: &TestWindow,
    cx: &mut TestAppContext,
) {
    let handle = window.shell.into();
    let start = place_in(handle, from.0, from.1, window, cx).center();
    let end = place_in(handle, to.0, to.1, window, cx).center();
    let move_to = |place, cx: &mut TestAppContext| {
        let mut visual = VisualTestContext::from_window(handle, cx);
        visual.simulate_mouse_move(place, MouseButton::Left, Modifiers::none());
    };
    let mut visual = VisualTestContext::from_window(handle, cx);
    visual.simulate_mouse_move(start, None, Modifiers::none());
    visual.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    let mut along = 0.0;
    wait_until("the element follows the pointer", cx, |cx| {
        along = f32::min(along + 0.02, 0.5);
        move_to(start + (end - start) * along, cx);
        let views = views(handle, window, cx);
        views.iter().any(|view| {
            view.read_with(cx, |view, cx| {
                let document = view.document().read(cx).document();
                let mut nodes = document.descendants(view.root());
                nodes.any(|(_, node)| match &node.kind {
                    NodeKind::Element(element) => element.classes().any(|own| own == carries),
                    NodeKind::Text(_) => false,
                })
            })
        })
    });
    let mut steps = 0;
    wait_until("the element is over the target", cx, |cx| {
        steps += 1;
        move_to(
            start + (end - start) * f32::min(0.5 + steps as f32 * 0.05, 1.0),
            cx,
        );
        steps == 30
    });
    let mut visual = VisualTestContext::from_window(handle, cx);
    visual.simulate_mouse_up(end, MouseButton::Left, Modifiers::none());
    visual.run_until_parked();
}
