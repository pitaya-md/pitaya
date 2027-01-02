//! The one place in the settings that asks for the password or the recovery key, which open private
//! vaults.

use gpui::{
    App, AppContext, Context, DismissEvent, Div, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, ParentElement, Render, SharedString, Styled, Subscription,
    Task, Window, div,
};
use language::{Text, tr};
use secrets::Secret;
use settings_ui::open_dialog;
use sync::RecoveryKey;
use sync_client::Client;
use ui::{
    Checkbox, PasswordField, TextFieldEvent, ThemeContext, ThemeFont, copy_secret, rems_from_px,
};

use crate::{
    SyncAccount,
    dialog::{self, quiet_button},
    form::{button, labelled},
    sentence,
};

const WIDTH: f32 = 400.;
pub(crate) const KEY_FIELD: Text = tr!("Password or Recovery Key");
pub(crate) const WRONG_KEY: Text =
    tr!("This is not the password or the recovery key of the account.");

/// Opens the keys of an account on this computer, and shows the recovery key when they are new.
pub(crate) struct KeyPrompt {
    account: Entity<SyncAccount>,
    password: Entity<PasswordField>,
    key_is_saved: bool,
    problem: Option<SharedString>,
    opening_page: Task<()>,
    focus: FocusHandle,
    _subscriptions: [Subscription; 2],
}

/// The account can open private vaults here, and no new key waits to be written down.
pub(crate) struct KeysOpen;

impl EventEmitter<KeysOpen> for KeyPrompt {}
impl EventEmitter<DismissEvent> for KeyPrompt {}

impl Focusable for KeyPrompt {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        match self.account.read(cx).new_recovery_key() {
            Some(_) => self.focus.clone(),
            None => self.password.focus_handle(cx),
        }
    }
}

pub(crate) fn are_keys_open(account: &SyncAccount) -> bool {
    let signed_in = account.signed_in();
    signed_in.is_some_and(|account| account.has_keys()) && account.new_recovery_key().is_none()
}

/// Asks for the password only when the keys are closed. The answer is whether they are open.
pub(crate) fn open_keys(
    account: &Entity<SyncAccount>,
    window: &mut Window,
    cx: &mut App,
) -> Task<bool> {
    if are_keys_open(account.read(cx)) {
        return Task::ready(true);
    }
    let prompt = cx.new(|cx| KeyPrompt::new(account.clone(), window, cx));
    let (tell, told) = async_channel::bounded(1);
    let told_open = tell.clone();
    let opened = cx.subscribe(&prompt, move |prompt, _: &KeysOpen, cx| {
        told_open.try_send(true).ok();
        prompt.update(cx, |_, cx| cx.emit(DismissEvent));
    });
    let closed = cx.subscribe(&prompt, move |_, _: &DismissEvent, _| {
        tell.try_send(false).ok();
    });
    open_dialog(tr!("Password"), prompt, window, cx);
    cx.spawn(async move |_| {
        let is_open = told.recv().await.unwrap_or(false);
        drop((opened, closed));
        is_open
    })
}

impl KeyPrompt {
    pub fn new(account: Entity<SyncAccount>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let password = cx.new(|cx| PasswordField::new(KEY_FIELD, window, cx));
        let subscriptions = [
            cx.subscribe(&password, |this, _, event, cx| {
                if *event == TextFieldEvent::Submitted {
                    this.unlock(cx);
                }
                cx.notify();
            }),
            cx.observe_in(&account, window, |this, account, window, cx| {
                cx.notify();
                let account = account.read(cx);
                if account.is_busy() {
                    return;
                }
                if account.signed_in().is_none() {
                    cx.emit(DismissEvent);
                } else if are_keys_open(account) {
                    cx.emit(KeysOpen);
                } else if account.new_recovery_key().is_some() {
                    window.focus(&this.focus, cx);
                }
            }),
        ];
        Self {
            account,
            password,
            key_is_saved: false,
            problem: None,
            opening_page: Task::ready(()),
            focus: cx.focus_handle(),
            _subscriptions: subscriptions,
        }
    }

    fn unlock(&mut self, cx: &mut Context<Self>) {
        let password = self.password.read(cx);
        if password.is_empty() || self.account.read(cx).is_busy() {
            return;
        }
        let password = Secret::new(password.text());
        self.password.update(cx, PasswordField::clear);
        self.problem = None;
        let work = self
            .account
            .update(cx, |account, cx| account.unlock(password, cx));
        // A new recovery key has to arrive in the account also when the dialog closes.
        cx.spawn(async move |this, cx| {
            let Err(error) = work.await else {
                return;
            };
            this.update(cx, |this, cx| {
                this.problem = Some(match error {
                    sync_client::Error::WrongPassword => WRONG_KEY.into(),
                    error => sentence(&error),
                });
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// The server ends the access of this computer with the old password, so the person signs in
    /// again after it.
    fn forgot(&mut self, cx: &mut Context<Self>) {
        self.problem = None;
        let account = self.account.clone();
        let opened = account.update(cx, |account, cx| {
            account.open_page(Client::forgotten_password_page, cx)
        });
        self.opening_page = cx.spawn(async move |this, cx| {
            let opened = opened.await;
            this.update(cx, |this, cx| {
                this.problem = opened.err().map(|error| sentence(&error));
                cx.notify();
            })
            .ok();
        });
        cx.notify();
    }

    fn press(
        cx: &Context<Self>,
        act: impl Fn(&mut Self, &mut Context<Self>) + 'static,
    ) -> impl Fn(&mut Window, &mut App) + 'static {
        let this = cx.weak_entity();
        move |_, cx| {
            this.update(cx, |this, cx| act(this, cx)).ok();
        }
    }
}

impl Render for KeyPrompt {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let account = self.account.read(cx);
        let is_busy = account.is_busy();
        let dialog = dialog::body(WIDTH)
            .track_focus(&self.focus)
            .debug_selector(|| "sync.key-prompt".to_owned());
        if let Some(key) = account.new_recovery_key() {
            let this = cx.weak_entity();
            let set_saved = move |is_saved, cx: &mut App| {
                this.update(cx, |this, cx| {
                    this.key_is_saved = is_saved;
                    cx.notify();
                })
                .ok();
            };
            let done = Self::press(cx, |this, cx| {
                this.account.update(cx, SyncAccount::recovery_key_is_saved);
            });
            return dialog
                .child(dialog::header(tr!("Save Your Recovery Key"), cx))
                .children(save_key(key, self.key_is_saved, set_saved, done, cx));
        }
        let email = account.signed_in().map(|account| account.email.clone());
        let is_disabled = is_busy || self.password.read(cx).is_empty();
        let forgot = Self::press(cx, Self::forgot);
        let unlock = Self::press(cx, Self::unlock);
        let problem = self.problem.clone().map(|text| dialog::problem(text, cx));
        dialog
            .child(dialog::header(tr!("Enter Your Password"), cx))
            .child(dialog::note(
                tr!(
                    "The password of {unwrap_or_default}, or its recovery key, opens your \
                     private vaults on this computer. You are asked once.",
                    unwrap_or_default = email.unwrap_or_default()
                ),
                cx,
            ))
            .child(labelled(
                "sync.unlock-password",
                KEY_FIELD,
                self.password.clone(),
            ))
            .children(problem)
            .child(dialog::buttons([
                quiet_button("sync.forgot", tr!("Forgot Password…"), is_busy, forgot),
                button("sync.unlock", tr!("Continue"), true, is_disabled, unlock),
            ]))
    }
}

fn key_box(key: &SharedString, cx: &App) -> Div {
    let theme = cx.theme();
    div()
        .debug_selector(|| "sync.new-key".to_owned())
        .px(rems_from_px(12.))
        .py(rems_from_px(10.))
        .rounded(rems_from_px(10.))
        .bg(theme.colors.fill_quiet)
        .theme_font(&theme.fonts.mono)
        .text_size(theme.metrics.font_size)
        .child(key.clone())
}

/// The new key of an account and what a person does with it, below the header of a dialog.
/// `set_saved` keeps the answer of the checkbox for the next time that this is drawn.
fn save_key(
    key: &RecoveryKey,
    is_saved: bool,
    set_saved: impl Fn(bool, &mut App) + 'static,
    done: impl Fn(&mut Window, &mut App) + 'static,
    cx: &App,
) -> [Div; 4] {
    let key = SharedString::from(key.to_printable().as_str().to_owned());
    let saved = Checkbox::new(
        "sync.key-saved",
        tr!("I saved the key in a safe place"),
        is_saved,
    )
    .on_toggle(move |is_saved, _, cx| set_saved(is_saved, cx));
    let copied = key.clone();
    let copy = move |window: &mut Window, cx: &mut App| copy_secret(&copied, window, cx);
    [
        dialog::note(
            tr!(
                "It opens your private vaults if you forget the password. Write it down or keep \
                 it in a password manager. Pitaya shows it only once."
            ),
            cx,
        ),
        key_box(&key, cx),
        div()
            .debug_selector(|| "sync.key-saved".to_owned())
            .child(saved),
        dialog::buttons([
            quiet_button("sync.copy-key", tr!("Copy"), false, copy),
            button("sync.key-done", tr!("Done"), true, !is_saved, done),
        ]),
    ]
}
