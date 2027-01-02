use gpui::{
    App, AppContext, Context, Entity, Focusable, IntoElement, ParentElement, Rems, Render,
    SharedString, Styled, Subscription, Window, div,
};
use language::Text;
use settings::VaultSettings;
use ui::{TextField, TextFieldEvent};

use crate::SettingsStore;

/// How a setting is shown as text, and what a text means for it.
pub(crate) trait Form: Clone + Send + Sync + 'static {
    fn show(&self, settings: &VaultSettings) -> SharedString;
    /// Returns whether the setting can be this text.
    fn set(&self, settings: &mut VaultSettings, text: &str) -> bool;
    /// What the user reads when it cannot.
    fn hint(&self) -> SharedString;
    /// What an empty field shows as an example.
    fn placeholder(&self) -> SharedString;
}

/// The [`Form`] of a setting that is always there.
#[derive(Clone, Copy)]
pub(crate) struct TextForm {
    pub show: fn(&VaultSettings) -> SharedString,
    pub set: fn(&mut VaultSettings, &str) -> bool,
    pub hint: Text,
    pub placeholder: &'static str,
}

impl Form for TextForm {
    fn show(&self, settings: &VaultSettings) -> SharedString {
        (self.show)(settings)
    }

    fn set(&self, settings: &mut VaultSettings, text: &str) -> bool {
        (self.set)(settings, text)
    }

    fn hint(&self) -> SharedString {
        self.hint.into()
    }

    fn placeholder(&self) -> SharedString {
        self.placeholder.into()
    }
}

/// A text field for a setting. It takes effect when the user leaves it or presses `enter`, so that
/// half a text never becomes the setting.
pub(crate) struct TextSetting<F = TextForm> {
    store: Entity<SettingsStore<VaultSettings>>,
    form: F,
    field: Entity<TextField>,
    width: Rems,
    /// The setting when it was last shown in the field.
    shown: SharedString,
    is_invalid: bool,
    _subscriptions: [Subscription; 3],
}

impl<F: Form> TextSetting<F> {
    pub fn new(
        store: &Entity<SettingsStore<VaultSettings>>,
        label: impl Into<SharedString>,
        width: Rems,
        form: F,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let shown = form.show(store.read(cx).get());
        let label = label.into();
        let field = cx.new(|cx| {
            let mut field = TextField::new(label, window, cx).placeholder(form.placeholder());
            field.set_text(&shown, cx);
            field
        });
        let subscriptions = [
            cx.subscribe(&field, |this, _, event, cx| match event {
                TextFieldEvent::Submitted | TextFieldEvent::Blurred => {
                    this.is_invalid = !this.commit(cx);
                    cx.notify();
                }
                TextFieldEvent::Cancelled => this.restore(cx),
                TextFieldEvent::Changed => {}
            }),
            cx.observe(store, |this, store, cx| {
                if this.form.show(store.read(cx).get()) != this.shown {
                    this.restore(cx);
                }
            }),
            cx.on_release(|this, cx| {
                this.commit(cx);
            }),
        ];
        Self {
            store: store.clone(),
            form,
            field,
            width,
            shown,
            is_invalid: false,
            _subscriptions: subscriptions,
        }
    }

    pub fn problem(&self) -> Option<SharedString> {
        self.is_invalid.then(|| self.form.hint())
    }

    /// Returns whether the setting can be what the field holds.
    fn commit(&mut self, cx: &mut App) -> bool {
        let text = self.field.read(cx).text(cx);
        let text = text.trim();
        if *text == *self.shown {
            return true;
        }
        let form = self.form.clone();
        if !form.set(&mut VaultSettings::default(), text) {
            return false;
        }
        let text = text.to_owned();
        self.store.update(cx, |store, cx| {
            store.update(
                move |settings| {
                    form.set(settings, &text);
                },
                cx,
            );
        });
        true
    }

    fn restore(&mut self, cx: &mut Context<Self>) {
        self.shown = self.form.show(self.store.read(cx).get());
        self.is_invalid = false;
        let shown = self.shown.clone();
        self.field
            .update(cx, |field, cx| field.set_text(&shown, cx));
        cx.notify();
    }
}

impl<F: Form> Focusable for TextSetting<F> {
    fn focus_handle(&self, cx: &App) -> gpui::FocusHandle {
        self.field.focus_handle(cx)
    }
}

impl<F: Form> Render for TextSetting<F> {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().w(self.width).child(self.field.clone())
    }
}
