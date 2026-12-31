use std::{cell::OnceCell, rc::Rc};

use gpui::{
    AppContext, ClipboardItem, Context, Entity, ParentElement, Styled, TestAppContext,
    VisualTestContext, div, px,
};
use pretty_assertions::assert_eq;
use ui::{PasswordField, TextFieldEvent};

use crate::{Log, View, area, click, press, show};

fn show_field<'a>(
    cx: &'a mut TestAppContext,
    log: &Log,
) -> (Entity<PasswordField>, &'a mut VisualTestContext) {
    let slot = Rc::new(OnceCell::<Entity<PasswordField>>::new());
    let (shown, log) = (slot.clone(), log.clone());
    let cx = show(cx, move |window, cx: &mut Context<View>| {
        let field = shown.get_or_init(|| {
            let field = cx.new(|cx| PasswordField::new("Password", window, cx));
            let events = log.clone();
            cx.subscribe(&field, move |_, _, event, _| {
                if *event != TextFieldEvent::Blurred {
                    events.add(format!("{event:?}"));
                }
            })
            .detach();
            field
        });
        div().child(area("field", div().w(px(200.0)).child(field.clone())))
    });
    let field = slot.get().expect("the field is on screen").clone();
    (field, cx)
}

fn text(field: &Entity<PasswordField>, cx: &mut VisualTestContext) -> String {
    field.read_with(cx, |field, _| field.text().to_string())
}

#[gpui::test]
fn a_password_is_edited_and_never_copied(cx: &mut TestAppContext) {
    let log = Log::default();
    let (field, cx) = show_field(cx, &log);
    click(cx, "field");
    cx.simulate_input("sénha");
    press(cx, "left left backspace");
    assert_eq!(text(&field, cx), "séha");
    press(cx, "enter");
    assert_eq!(log.take().last().map(String::as_str), Some("Submitted"));

    cx.write_to_clipboard(ClipboardItem::new_string("other\n".to_owned()));
    press(cx, "cmd-a cmd-c cmd-x");
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied.as_deref(), Some("other\n"));
    assert_eq!(text(&field, cx), "séha");
    press(cx, "cmd-v");
    assert_eq!(text(&field, cx), "other");
    press(cx, "cmd-z");
    assert_eq!(text(&field, cx), "other");
    assert!(!format!("{:?}", log.take()).contains("other"));
}

#[gpui::test]
fn the_keyboard_is_protected_only_while_someone_types(cx: &mut TestAppContext) {
    let (field, cx) = show_field(cx, &Log::default());
    let is_protected =
        |cx: &mut VisualTestContext| field.read_with(cx, |field, _| field.has_secure_input());
    assert!(!is_protected(cx));
    click(cx, "field");
    assert!(is_protected(cx));
    cx.deactivate_window();
    assert!(!is_protected(cx));
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    assert!(is_protected(cx));
    cx.update(|window, cx| window.blur(cx));
    cx.run_until_parked();
    assert!(!is_protected(cx));
}
