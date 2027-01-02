use gpui::{
    AppContext, Context, Div, Entity, InteractiveElement, IntoElement, ParentElement, Render,
    SharedString, Styled, Subscription, Window, div,
};
use language::tr;
use ui::{Button, IconName, MenuItem, Popover, Spinner, Tooltip, rems_from_px};
use updates::Update;
use workspace::{ActiveItem, IdTaken, StatusItem, StatusItemKind, StatusItemKinds, StatusPlace};

use crate::{
    show_page,
    updater::{State, Updater},
};

/// Shows what the person started, a download, and what needs a decision. It is empty otherwise.
struct UpdateStatus {
    _follow: Subscription,
}

pub(crate) fn register(cx: &mut gpui::App) -> Result<(), IdTaken> {
    let kind = StatusItemKind::new("updates", StatusPlace::End, |_, _, cx| {
        let updater = Updater::of(cx);
        cx.new(|cx| UpdateStatus {
            _follow: cx.observe(&updater, |_, _, cx| cx.notify()),
        })
    });
    StatusItemKinds::add(kind, cx)
}

impl StatusItem for UpdateStatus {
    fn active_item_changed(
        &mut self,
        _: Option<&ActiveItem>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) {
    }
}

impl UpdateStatus {
    /// Leads to the settings, where the rest about it is.
    fn activity(words: impl Into<SharedString>) -> Div {
        let words = words.into();
        let button = Button::status_item("update-status", words.clone());
        div()
            .flex()
            .items_center()
            .gap(rems_from_px(4.))
            .child(Spinner::new("update-working", words).size(rems_from_px(12.)))
            .child(button.on_click(|_, _, cx| show_page(cx)))
    }

    fn problem(problem: SharedString, updater: Entity<Updater>) -> Div {
        let button = Button::status_item("update-status", tr!("Update Failed"))
            .icon(IconName::TriangleWarning);
        let button = button.tooltip(Tooltip::new(problem));
        let menu = Popover::menu(button, move |menu, _, cx| {
            let is_waiting = matches!(updater.read(cx).state(), State::Ready(..));
            let (again, dismiss) = (updater.clone(), updater.clone());
            menu.item(
                MenuItem::new(tr!("Try Again"), move |_, cx| {
                    again.update(cx, Updater::check)
                })
                .disabled(is_waiting),
            )
            .item(MenuItem::new(tr!("Dismiss"), move |_, cx| {
                dismiss.update(cx, Updater::dismiss_problem);
            }))
            .separator()
            .item(settings())
        });
        div().child(menu)
    }

    fn found(label: String, update: &Update, updater: Entity<Updater>) -> Div {
        let page = update.page.to_string();
        let button = Button::status_item("update-status", label);
        let menu = Popover::menu(button, move |menu, _, cx| {
            let state = updater.read(cx);
            let menu = if matches!(state.state(), State::Ready(..)) {
                let has_failed = state.failure().is_some();
                let installs = state.installs_on_quit(cx);
                let updater = updater.clone();
                let menu = menu.item(MenuItem::new(tr!("Restart Now"), move |_, cx| {
                    updater.update(cx, Updater::restart);
                }));
                if has_failed {
                    menu
                } else {
                    let choice = MenuItem::new(tr!("Install When Pitaya Quits"), move |_, cx| {
                        Updater::set_installs_on_quit(!installs, cx);
                    });
                    menu.item(choice.checked(installs))
                }
            } else {
                let page = page.clone();
                menu.item(MenuItem::new(tr!("Open Download Page"), move |_, cx| {
                    cx.open_url(&page);
                }))
            };
            menu.separator().item(settings())
        });
        div().child(menu)
    }
}

fn settings() -> MenuItem {
    MenuItem::new(tr!("Update Settings…"), |_, cx| show_page(cx))
}

impl Render for UpdateStatus {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let updater = Updater::of(cx);
        let state = updater.read(cx);
        let item = match state.state() {
            State::Ready(update, _) => Some(Self::found(
                tr!("Restart to Update").to_string(),
                update,
                updater.clone(),
            )),
            State::Available(update, _) => {
                let label = tr!("Pitaya {version} Is Available", version = update.version);
                Some(Self::found(label, update, updater.clone()))
            }
            State::Checking if state.is_by_hand() => {
                Some(Self::activity(tr!("Checking for Updates…")))
            }
            State::Downloading { .. } => {
                let percent = state.state().percent().unwrap_or_default();
                Some(Self::activity(tr!("Downloading Update… {percent}%")))
            }
            _ => state
                .new_problem()
                .map(|problem| Self::problem(problem, updater.clone())),
        };
        let item = item.map(|item| item.debug_selector(|| "update-status".to_owned()));
        div().children(item)
    }
}
