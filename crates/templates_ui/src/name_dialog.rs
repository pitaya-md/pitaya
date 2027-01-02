use std::rc::Rc;

use gpui::{
    App, AppContext, Context, DismissEvent, Entity, EventEmitter, FocusHandle, Focusable,
    IntoElement, ParentElement, Render, SharedString, Styled, Subscription, Window, div,
};
use language::{Text, tr};
use ui::{Button, ButtonVariant, Label, LabelSize, TextField, TextFieldEvent, Tone, rems_from_px};

const WIDTH: f32 = 380.;

/// What the user typed.
pub struct Names {
    pub name: String,
    /// `None` when the dialog does not ask for a folder.
    pub folder: Option<String>,
}

type OnConfirm = Rc<dyn Fn(Names, &mut Window, &mut App)>;

/// Asks for the name of something new, and for its folder when that is needed.
pub struct NameDialog {
    heading: SharedString,
    confirm: SharedString,
    name: Entity<TextField>,
    folder: Entity<TextField>,
    has_folder: bool,
    is_name_required: bool,
    on_confirm: Option<OnConfirm>,
    _subscriptions: [Subscription; 2],
}

impl NameDialog {
    /// `placeholder` says what the name is when the user leaves it empty.
    pub fn new(
        heading: impl Into<SharedString>,
        confirm: impl Into<SharedString>,
        placeholder: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let placeholder = placeholder.into();
        let name = cx.new(|cx| TextField::new(tr!("Name"), window, cx).placeholder(placeholder));
        let folder =
            cx.new(|cx| TextField::new(tr!("Folder"), window, cx).placeholder(tr!("Vault folder")));
        let subscriptions = [&name, &folder].map(|field| {
            cx.subscribe_in(field, window, |this, _, event, window, cx| match event {
                TextFieldEvent::Submitted => this.submit(window, cx),
                TextFieldEvent::Changed => cx.notify(),
                TextFieldEvent::Cancelled | TextFieldEvent::Blurred => {}
            })
        });
        Self {
            heading: heading.into(),
            confirm: confirm.into(),
            name,
            folder,
            has_folder: false,
            is_name_required: false,
            on_confirm: None,
            _subscriptions: subscriptions,
        }
    }

    pub fn name(self, name: &str, cx: &mut Context<Self>) -> Self {
        self.name.update(cx, |field, cx| field.set_text(name, cx));
        self
    }

    pub fn required(mut self) -> Self {
        self.is_name_required = true;
        self
    }

    pub fn folder(mut self, folder: &str, cx: &mut Context<Self>) -> Self {
        self.has_folder = true;
        self.folder
            .update(cx, |field, cx| field.set_text(folder, cx));
        self
    }

    pub fn on_confirm(mut self, confirm: impl Fn(Names, &mut Window, &mut App) + 'static) -> Self {
        self.on_confirm = Some(Rc::new(confirm));
        self
    }

    fn is_complete(&self, cx: &App) -> bool {
        !self.is_name_required || !self.name.read(cx).text(cx).trim().is_empty()
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_complete(cx) {
            return;
        }
        let names = Names {
            name: self.name.read(cx).text(cx),
            folder: self.has_folder.then(|| self.folder.read(cx).text(cx)),
        };
        cx.emit(DismissEvent);
        if let Some(confirm) = self.on_confirm.take() {
            window.defer(cx, move |window, cx| confirm(names, window, cx));
        }
    }
}

impl EventEmitter<DismissEvent> for NameDialog {}

impl Focusable for NameDialog {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.name.focus_handle(cx)
    }
}

fn labelled(label: Text, field: Entity<TextField>) -> impl IntoElement {
    let label = Label::new(label).size(LabelSize::Small).tone(Tone::Muted);
    div()
        .flex()
        .flex_col()
        .gap(rems_from_px(4.))
        .child(label)
        .child(field)
}

impl Render for NameDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let cancel = Button::new("cancel", tr!("Cancel"))
            .variant(ButtonVariant::Secondary)
            .on_click(cx.listener(|_, _, _, cx| cx.emit(DismissEvent)));
        let confirm = Button::new("confirm", self.confirm.clone())
            .disabled(!self.is_complete(cx))
            .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx)));
        let folder = self
            .has_folder
            .then(|| labelled(tr!("Folder"), self.folder.clone()));
        let buttons = div().flex().justify_end().gap(rems_from_px(8.));
        div()
            .w(rems_from_px(WIDTH))
            .max_w_full()
            .p(rems_from_px(20.))
            .flex()
            .flex_col()
            .gap(rems_from_px(14.))
            .child(Label::new(self.heading.clone()).size(LabelSize::Large))
            .child(labelled(tr!("Name"), self.name.clone()))
            .children(folder)
            .child(buttons.child(cancel).child(confirm))
    }
}
