use editor::actions::SelectAll;
use gpui::{App, KeyBinding, Window, actions};

actions!(
    ui,
    [
        /// Moves the focus to the next control.
        FocusNext,
        /// Moves the focus to the previous control.
        FocusPrevious,
        /// Moves to the next item of a menu, tree or tab bar.
        SelectNext,
        /// Moves to the previous item of a menu, tree or tab bar.
        SelectPrevious,
        /// Moves to the first item of a menu, tree or tab bar.
        SelectFirst,
        /// Moves to the last item of a menu, tree or tab bar.
        SelectLast,
        /// Selects the next item too.
        ExtendToNext,
        /// Selects the previous item too.
        ExtendToPrevious,
        /// Selects everything up to the first item.
        ExtendToFirst,
        /// Selects everything down to the last item.
        ExtendToLast,
        /// Goes on with a name that the user types, or runs the highlighted item.
        TypeOrConfirm,
        /// Shows what a tree node holds, or moves into it.
        Expand,
        /// Hides what a tree node holds, or moves out to its parent.
        Collapse,
        /// Runs the highlighted item.
        Confirm,
        /// Dismisses the topmost popup or dialog.
        Cancel,
        /// Opens the context menu of what has the focus.
        ShowContextMenu,
        /// Keeps the text of a field that saves it when it closes, because its window may close.
        KeepTyped,
    ]
);

pub(crate) const MENU: &str = "Menu";
pub(crate) const MODAL: &str = "Modal";
pub(crate) const POPUP: &str = "Popup";
pub(crate) const PROMPT: &str = "Prompt";
pub(crate) const SEGMENTED_CONTROL: &str = "SegmentedControl";
pub(crate) const SLIDER: &str = "Slider";
pub(crate) const TAB_BAR: &str = "TabBar";
pub(crate) const TREE: &str = "Tree";

pub(crate) fn bind_keys(cx: &mut App) {
    let select_all = match cx.platform_info().is_mac() {
        true => "cmd-a",
        false => "ctrl-a",
    };
    cx.bind_keys([
        KeyBinding::new("tab", FocusNext, None),
        KeyBinding::new("shift-tab", FocusPrevious, None),
        KeyBinding::new("shift-f10", ShowContextMenu, None),
        KeyBinding::new("escape", Cancel, Some(POPUP)),
        KeyBinding::new("escape", Cancel, Some(MODAL)),
        KeyBinding::new("escape", Cancel, Some(PROMPT)),
        KeyBinding::new("enter", Confirm, Some(PROMPT)),
        KeyBinding::new("down", SelectNext, Some(MENU)),
        KeyBinding::new("up", SelectPrevious, Some(MENU)),
        KeyBinding::new("home", SelectFirst, Some(MENU)),
        KeyBinding::new("end", SelectLast, Some(MENU)),
        KeyBinding::new("enter", Confirm, Some(MENU)),
        KeyBinding::new("space", Confirm, Some(MENU)),
        KeyBinding::new("tab", Cancel, Some(MENU)),
        KeyBinding::new("right", SelectNext, Some(SEGMENTED_CONTROL)),
        KeyBinding::new("left", SelectPrevious, Some(SEGMENTED_CONTROL)),
        KeyBinding::new("right", SelectNext, Some(SLIDER)),
        KeyBinding::new("up", SelectNext, Some(SLIDER)),
        KeyBinding::new("left", SelectPrevious, Some(SLIDER)),
        KeyBinding::new("down", SelectPrevious, Some(SLIDER)),
        KeyBinding::new("right", SelectNext, Some(TAB_BAR)),
        KeyBinding::new("left", SelectPrevious, Some(TAB_BAR)),
        KeyBinding::new("home", SelectFirst, Some(TAB_BAR)),
        KeyBinding::new("end", SelectLast, Some(TAB_BAR)),
        KeyBinding::new("down", SelectNext, Some(TREE)),
        KeyBinding::new("up", SelectPrevious, Some(TREE)),
        KeyBinding::new("home", SelectFirst, Some(TREE)),
        KeyBinding::new("end", SelectLast, Some(TREE)),
        KeyBinding::new("right", Expand, Some(TREE)),
        KeyBinding::new("left", Collapse, Some(TREE)),
        KeyBinding::new("enter", Confirm, Some(TREE)),
        KeyBinding::new("space", TypeOrConfirm, Some(TREE)),
        KeyBinding::new("shift-down", ExtendToNext, Some(TREE)),
        KeyBinding::new("shift-up", ExtendToPrevious, Some(TREE)),
        KeyBinding::new("shift-home", ExtendToFirst, Some(TREE)),
        KeyBinding::new("shift-end", ExtendToLast, Some(TREE)),
        KeyBinding::new(select_all, SelectAll, Some(TREE)),
        KeyBinding::new("escape", Cancel, Some(TREE)),
    ]);
}

/// Moves the focus in the active window, unless a dialog there keeps the focus to itself.
pub(crate) fn register_focus_navigation(cx: &mut App) {
    cx.on_action(|_: &FocusNext, cx| move_focus(Window::focus_next, cx));
    cx.on_action(|_: &FocusPrevious, cx| move_focus(Window::focus_prev, cx));
}

/// Deferred because the window is busy dispatching the action.
fn move_focus(step: fn(&mut Window, &mut App), cx: &mut App) {
    cx.defer(move |cx| {
        if let Some(window) = cx.active_window() {
            window.update(cx, |_, window, cx| step(window, cx)).ok();
        }
    });
}
