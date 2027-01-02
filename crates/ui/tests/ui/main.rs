mod dialog_buttons;
mod password_fields;
mod theme_rules;

use std::cell::RefCell;
use std::rc::Rc;

use gpui::{
    AnyElement, Bounds, Context, InteractiveElement, IntoElement, KeyUpEvent, Keystroke, Modifiers,
    ParentElement, Pixels, Render, Styled, TestAppContext, VisualTestContext, Window, div,
};

type Content = Box<dyn Fn(&mut Window, &mut Context<View>) -> AnyElement>;

struct View(Content);

impl Render for View {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child((self.0)(window, cx))
    }
}

/// Opens a window whose content is drawn anew in every frame.
fn show<E: IntoElement>(
    cx: &mut TestAppContext,
    content: impl Fn(&mut Window, &mut Context<View>) -> E + 'static,
) -> &mut VisualTestContext {
    cx.update(ui::init);
    let content: Content = Box::new(move |window, cx| content(window, cx).into_any_element());
    let (_, cx) = cx.add_window_view(|_, _| View(content));
    cx.update(|window, _| window.activate_window());
    cx.simulate_accessibility_activation();
    cx
}

/// Names an element, so that [`click`] finds it.
fn area(name: &'static str, content: impl IntoElement) -> impl IntoElement {
    let area = div().debug_selector(|| name.to_owned()).child(content);
    div().flex().child(area)
}

fn bounds(cx: &mut VisualTestContext, name: &'static str) -> Bounds<Pixels> {
    cx.debug_bounds(name).expect("the area is on screen")
}

fn click(cx: &mut VisualTestContext, name: &'static str) {
    let center = bounds(cx, name).center();
    cx.simulate_click(center, Modifiers::none());
}

/// Presses and releases each of the keys, because buttons act on the release.
fn press(cx: &mut VisualTestContext, keys: &'static str) {
    for key in keys.split(' ') {
        cx.simulate_keystrokes(key);
        let keystroke = Keystroke::parse(key).expect("the key exists");
        cx.simulate_event(KeyUpEvent { keystroke });
    }
}

/// What the handlers of a test's content were called with.
#[derive(Clone, Default)]
struct Log(Rc<RefCell<Vec<String>>>);

impl Log {
    fn add(&self, entry: impl Into<String>) {
        self.0.borrow_mut().push(entry.into());
    }

    fn take(&self) -> Vec<String> {
        self.0.take()
    }
}
