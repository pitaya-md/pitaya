use std::collections::HashSet;

use drawing::Sheet;
use gpui::{
    AppContext, Context, Entity, Focusable, InteractiveElement, IntoElement, MouseButton,
    ParentElement, SharedString, StatefulInteractiveElement, Styled, Subscription, Window, div, px,
};
use language::tr;
use markdown_ui::{LinkTarget, OpenLink};
use ui::{Button, ControlSize, Icon, IconName, TextField, TextFieldEvent, ThemeContext, Tooltip};

use super::DrawingBoard;

/// The user followed a link, which can show something behind a window over the note.
pub(crate) struct LinkFollowed;

/// What the field in the bar is for.
enum Subject {
    LinkOf(String),
    Title,
}

/// The field for the link of an element, or for the title of the drawing.
pub(super) struct Linking {
    subject: Subject,
    field: Entity<TextField>,
    _subscription: Subscription,
}

impl DrawingBoard {
    /// The element whose link the user can change.
    pub(super) fn linkable(&self) -> Option<&str> {
        self.sheet.only(&self.selected)
    }

    pub(super) fn edit_link(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.finish_writing(cx);
        self.finish_linking(cx);
        if self.is_read_only(cx) {
            return;
        }
        let Some(id) = self.linkable().map(str::to_owned) else {
            return;
        };
        let link = self.sheet.link(&id).unwrap_or_default().to_owned();
        let field = cx.new(|cx| {
            let field = TextField::new(tr!("Link"), window, cx);
            let mut field = field.placeholder(tr!("https://example.com or Note.md"));
            field.set_text(&link, cx);
            field
        });
        self.show_field(Subject::LinkOf(id), field, window, cx);
    }

    pub(super) fn edit_title(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.finish_writing(cx);
        self.finish_linking(cx);
        if self.is_read_only(cx) || self.problem.is_some() {
            return;
        }
        let title = self.sheet.title().to_owned();
        let field = cx.new(|cx| {
            let mut field = TextField::new(tr!("Drawing Title"), window, cx);
            field.set_text(&title, cx);
            field.select(0..title.len(), cx);
            field
        });
        self.show_field(Subject::Title, field, window, cx);
    }

    fn show_field(
        &mut self,
        subject: Subject,
        field: Entity<TextField>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let subscription =
            cx.subscribe_in(&field, window, |this, _, event, window, cx| match event {
                TextFieldEvent::Submitted => {
                    this.finish_linking(cx);
                    this.focus.focus(window, cx);
                }
                TextFieldEvent::Blurred => this.finish_linking(cx),
                TextFieldEvent::Changed | TextFieldEvent::Cancelled => {}
            });
        field.focus_handle(cx).focus(window, cx);
        self.linking = Some(Linking {
            subject,
            field,
            _subscription: subscription,
        });
        cx.notify();
    }

    pub(super) fn finish_linking(&mut self, cx: &mut Context<Self>) {
        let Some(Linking { subject, field, .. }) = self.linking.take() else {
            return;
        };
        let text = field.read(cx).text(cx);
        match subject {
            Subject::LinkOf(id) => {
                if !self.sheet.unlocked(&HashSet::from([id.clone()])).is_empty() {
                    self.change(|sheet: &Sheet| sheet.with_link(&id, &text), cx);
                }
            }
            Subject::Title => self.change(|sheet: &Sheet| sheet.with_title(&text), cx),
        }
        cx.notify();
    }

    /// Follows a link as if it were in the text of the note.
    pub(super) fn follow_link(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(address) = self.sheet.link(id).map(str::to_owned) else {
            return;
        };
        self.finish_writing(cx);
        let from = self.document.read(cx).path().clone();
        let workspace = self.workspace.clone();
        cx.emit(LinkFollowed);
        window.defer(cx, move |window, cx| {
            workspace
                .update(cx, |workspace, cx| {
                    let link = OpenLink {
                        target: LinkTarget::Destination(address),
                        in_new_tab: true,
                    };
                    workspace.open_link(from, link, window, cx);
                })
                .ok();
        });
    }

    pub(super) fn link_bar(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let linking = self.linking.as_ref()?;
        let icon = match linking.subject {
            Subject::LinkOf(_) => IconName::Link,
            Subject::Title => IconName::PencilLine,
        };
        Some(
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(6.))
                .p(px(6.))
                .border_b_1()
                .border_color(cx.theme().colors.border_subtle)
                .child(Icon::new(icon))
                .child(div().flex_1().min_w_0().child(linking.field.clone()))
                .child(
                    Button::new("drawing-link-done", tr!("Done"))
                        .size(ControlSize::Small)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.finish_linking(cx);
                            this.focus.focus(window, cx);
                        })),
                ),
        )
    }

    /// A mark at each element with a link, which opens it on a click.
    pub(super) fn link_marks(&self, cx: &mut Context<Self>) -> Vec<impl IntoElement + use<>> {
        let Some(camera) = self.camera else {
            return Vec::new();
        };
        let colors = &cx.theme().colors;
        let (background, border) = (colors.background, colors.border_subtle);
        let links = self.draft().links().enumerate();
        let marks = links.map(|(number, (id, address, corner))| {
            let at = camera.shown(corner);
            let (id, address) = (id.to_owned(), SharedString::from(address.to_owned()));
            div()
                .id(("drawing-link", number))
                .debug_selector(move || format!("drawing-link-{number}"))
                .absolute()
                .left(at.x + px(6.))
                .top(at.y - px(26.))
                .p(px(3.))
                .rounded(px(4.))
                .border_1()
                .border_color(border)
                .bg(background)
                .cursor_pointer()
                .occlude()
                .tooltip(Tooltip::new(address).build())
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, _, window, cx| this.follow_link(&id, window, cx)))
                .child(Icon::new(IconName::Link))
        });
        marks.collect()
    }
}
