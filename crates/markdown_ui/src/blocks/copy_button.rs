use crate::style::MarkdownStyle;
use gpui::{
    AnyElement, App, InteractiveElement, IntoElement, ParentElement, Pixels, Role, SharedString,
    Size, StatefulInteractiveElement, Styled, Task, Window, div, px,
};
use language::tr;
use std::time::Duration;

/// How long the check mark stays after a click.
const CONFIRMATION: Duration = Duration::from_millis(1500);
const GROUP: &str = "copy";

/// The language of code at the right end of a line of the size `place`, which becomes a button to
/// copy the code under the pointer. It takes no space from the text.
pub(crate) fn copy_button(
    language: SharedString,
    style: &MarkdownStyle,
    place: Size<Pixels>,
    copy: impl Fn(&mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let confirmation = window.use_keyed_state("copied", cx, |_, _| None::<Task<()>>);
    let is_copied = confirmation.read(cx).is_some();
    let language = match is_copied {
        true => tr!("Copied").into(),
        false => language,
    };
    let action = if is_copied {
        tr!("Copied")
    } else {
        tr!("Copy")
    };
    let button = div()
        .id("copy")
        .role(Role::Button)
        .aria_label(tr!("Copy code"))
        .group(GROUP)
        .relative()
        .flex()
        .justify_end()
        .cursor_pointer()
        .block_mouse_except_scroll()
        .font_family(style.editor_style().text.font_family.clone())
        .text_size(style.parts.label_size)
        .text_color(style.parts.faint)
        .on_click(move |_, _, cx| {
            copy(cx);
            confirmation.update(cx, |confirmation, cx| {
                *confirmation = Some(cx.spawn(async move |confirmation, cx| {
                    cx.background_executor().timer(CONFIRMATION).await;
                    confirmation
                        .update(cx, |confirmation, cx| {
                            *confirmation = None;
                            cx.notify();
                        })
                        .unwrap_or_else(|error| log::debug!("the button is gone: {error}"));
                }));
                cx.notify();
            });
        })
        .child(
            div()
                .min_w(style.parts.label_size * 3.)
                .text_right()
                .group_hover(GROUP, |language| language.invisible())
                .child(language),
        )
        .child(
            div()
                .absolute()
                .right_0()
                .invisible()
                .group_hover(GROUP, |action| action.visible())
                .child(action.as_str()),
        );
    div()
        .relative()
        .w(px(0.))
        .h(place.height)
        .child(
            div()
                .absolute()
                .w(place.width)
                .h(place.height)
                .flex()
                .items_center()
                .justify_end()
                .child(button),
        )
        .into_any_element()
}
