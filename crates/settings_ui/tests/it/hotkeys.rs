use std::{cell::RefCell, rc::Rc};

use gpui::{
    Action, Context, FocusHandle, InteractiveElement, IntoElement, KeyBinding,
    KeyBindingContextPredicate, Render, TestAppContext, VisualTestContext, Window, actions, div,
};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};
use settings::{Overrides, Scope, SettingsFile};
use settings_ui::{Command, Hotkeys};

actions!(hotkeys_test, [New, Close, Bold, Other]);

/// What a plugin's commands run. They are one type and differ in the id.
#[derive(Clone, PartialEq, Action)]
#[action(namespace = hotkeys_test, no_json)]
struct RunPlugin(&'static str);

type Ran = Rc<RefCell<Vec<&'static str>>>;

struct View {
    focus: FocusHandle,
    ran: Ran,
}

impl Render for View {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let log = |name| {
            let ran = Rc::clone(&self.ran);
            move || ran.borrow_mut().push(name)
        };
        let (new, close, bold, other) = (log("new"), log("close"), log("bold"), log("other"));
        let ran = Rc::clone(&self.ran);
        div()
            .key_context("Editor")
            .track_focus(&self.focus)
            .on_action(move |_: &New, _, _| new())
            .on_action(move |_: &Close, _, _| close())
            .on_action(move |_: &Bold, _, _| bold())
            .on_action(move |_: &Other, _, _| other())
            .on_action(move |action: &RunPlugin, _, _| ran.borrow_mut().push(action.0))
    }
}

fn commands() -> [Command; 3] {
    let editor = KeyBindingContextPredicate::parse("Editor").unwrap();
    [
        Command::new("file.new", "New Note", "File", Box::new(New)).keys("secondary-n"),
        Command::new("file.close-tab", "Close Tab", "File", Box::new(Close))
            .keys("secondary-w")
            .keys("secondary-k secondary-right"),
        Command::new("format.bold", "Bold", "Format", Box::new(Bold)).within(Scope::Editor, editor),
    ]
}

fn open(cx: &mut TestAppContext) -> (Ran, &mut VisualTestContext) {
    let ran = Ran::default();
    let log = Rc::clone(&ran);
    cx.update(|cx| {
        cx.bind_keys([
            KeyBinding::new("f5", Other, None),
            KeyBinding::new("ctrl-alt-b", Bold, Some("Editor")),
        ]);
        Hotkeys::register(commands(), cx);
    });
    let (_, cx) = cx.add_window_view(|window, cx| {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        View { focus, ran: log }
    });
    (ran, cx)
}

fn overrides(stored: Value) -> Overrides {
    Overrides::read(stored.as_object().unwrap())
}

fn press(cx: &mut VisualTestContext, ran: &Ran, keys: &str) -> Vec<&'static str> {
    let keys = keys.replace(
        "main",
        if cfg!(target_os = "macos") {
            "cmd"
        } else {
            "ctrl"
        },
    );
    cx.simulate_keystrokes(&keys);
    ran.take()
}

#[gpui::test]
fn overrides_change_the_keymap_and_give_it_back(cx: &mut TestAppContext) {
    let (ran, cx) = open(cx);
    assert_eq!(press(cx, &ran, "main-n"), ["new"]);
    assert_eq!(press(cx, &ran, "main-k main-right"), ["close"]);

    let changed = overrides(json!({
        "file.new": {"keys": "mod+shift+j"},
        "file.close-tab": {"enabled": false},
        "format.bold": {"keys": "mod+shift+}"},
        "gone:command": {"keys": "mod+n"},
    }));
    cx.update(|_, cx| Hotkeys::apply(&changed, cx));
    assert!(press(cx, &ran, "main-n").is_empty());
    assert_eq!(press(cx, &ran, "main-shift-j"), ["new"]);
    assert!(press(cx, &ran, "main-w").is_empty());
    assert!(press(cx, &ran, "ctrl-alt-b").is_empty());
    assert_eq!(press(cx, &ran, "main-}"), ["bold"]);
    assert_eq!(press(cx, &ran, "f5"), ["other"]);

    cx.update(|_, cx| Hotkeys::apply(&Overrides::default(), cx));
    assert_eq!(press(cx, &ran, "main-n"), ["new"]);
    assert_eq!(press(cx, &ran, "main-w"), ["close"]);
    assert_eq!(press(cx, &ran, "ctrl-alt-b"), ["bold"]);
    assert!(press(cx, &ran, "main-shift-j").is_empty());
}
