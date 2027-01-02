use gpui::{
    App, AppContext, Context, DismissEvent, Div, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, ParentElement, Render, SharedString, Styled, Subscription,
    Window, div,
};
use language::{Text, tr};
use settings_ui::open_dialog;
use sync_engine::link::Server;
use ui::{Icon, IconName, Label, PopUpButton, Tone, rems_from_px};

use crate::{
    BrowserSignInView, SyncAccount,
    browser::SignedInTo,
    dialog::{self, WIDTH},
    services::server_at,
    setup::name_of_server,
};

/// The accounts on the server of `account` that can do something now.
pub fn signed_in_beside(account: &Entity<SyncAccount>, cx: &App) -> Vec<Entity<SyncAccount>> {
    let mut accounts = SyncAccount::all_on(account.read(cx).server(), cx);
    accounts.retain(|account| account.read(cx).signed_in().is_some());
    accounts
}

/// Chooses between accounts of one server. Nothing when there is no choice.
pub fn account_choice(
    id: &'static str,
    label: impl Into<SharedString>,
    accounts: Vec<Entity<SyncAccount>>,
    current: &Entity<SyncAccount>,
    choose: impl Fn(&Entity<SyncAccount>, &mut Window, &mut App) + 'static,
    cx: &App,
) -> Option<Div> {
    let selected = accounts.iter().position(|account| account == current)?;
    if accounts.len() < 2 {
        return None;
    }
    let emails = accounts.iter().map(|account| {
        let email = account.read(cx).email().unwrap_or_default();
        email.to_owned()
    });
    let emails: Vec<_> = emails.collect();
    let choice = PopUpButton::new(id, label, emails, selected);
    let choice = choice.on_select(move |index, window, cx| {
        if let Some(account) = accounts.get(index) {
            choose(account, window, cx);
        }
    });
    Some(div().debug_selector(|| id.to_owned()).child(choice))
}

type Done = Box<dyn Fn(&Entity<SyncAccount>, &mut App)>;

/// Signs in to an account of a server, or to one more.
pub(crate) struct AccountDialog {
    title: Text,
    account: Entity<SyncAccount>,
    sign_in: Entity<BrowserSignInView>,
    focus: FocusHandle,
    _signed_in: Subscription,
}

impl EventEmitter<DismissEvent> for AccountDialog {}

impl Focusable for AccountDialog {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl AccountDialog {
    pub fn open(
        account: Entity<SyncAccount>,
        is_another: bool,
        done: impl Fn(&Entity<SyncAccount>, &mut App) + 'static,
        window: &mut Window,
        cx: &mut App,
    ) {
        let title = if is_another {
            tr!("Add Account")
        } else {
            tr!("Sign In")
        };
        let dialog = cx.new(|cx| Self::new(title, account, is_another, Box::new(done), window, cx));
        open_dialog(title, dialog, window, cx);
    }

    fn new(
        title: Text,
        account: Entity<SyncAccount>,
        is_another: bool,
        done: Done,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let signs_in = account.clone();
        let sign_in = cx.new(|cx| match is_another {
            true => BrowserSignInView::for_another(signs_in, window, cx),
            false => BrowserSignInView::in_dialog(signs_in, window, cx),
        });
        let signed_in = cx.subscribe(&sign_in, move |_, _, SignedInTo(account), cx| {
            done(account, cx);
            cx.emit(DismissEvent);
        });
        Self {
            title,
            account,
            sign_in,
            focus: cx.focus_handle(),
            _signed_in: signed_in,
        }
    }
}

impl Render for AccountDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let server = server_at(self.account.read(cx).server(), cx);
        let icon = match server {
            Server::Official => IconName::Cloud,
            Server::SelfHosted(_) => IconName::Server,
        };
        let server = div()
            .flex()
            .items_center()
            .gap(rems_from_px(8.))
            .child(Icon::new(icon))
            .child(Label::new(name_of_server(&server)).tone(Tone::Secondary));
        dialog::body(WIDTH)
            .child(dialog::header(self.title, cx))
            .child(server)
            .child(self.sign_in.clone())
    }
}
