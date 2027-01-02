use gpui::{
    AppContext, Context, Div, Entity, InteractiveElement, IntoElement, ParentElement, Render,
    Styled, Subscription, Window, div,
};
use language::tr;
use ui::{Button, IconName, MenuItem, Popover, Spinner, rems_from_px};
use workspace::{
    ActiveItem, Commands, IdTaken, StatusItem, StatusItemKind, StatusItemKinds, StatusPlace,
};

use crate::{SHOW_RESULT, job::VaultImport};

/// Shows how far an import is, and that there is a result to see. It is empty otherwise.
struct ImportStatus {
    import: Entity<VaultImport>,
    _follow: Subscription,
}

pub(crate) fn register(cx: &mut gpui::App) -> Result<(), IdTaken> {
    let kind = StatusItemKind::new("import", StatusPlace::End, |request, _, cx| {
        let import = VaultImport::of(&request.vault, cx);
        cx.new(|cx| ImportStatus {
            _follow: cx.observe(&import, |_, _, cx| cx.notify()),
            import,
        })
    });
    StatusItemKinds::add(kind, cx)
}

impl StatusItem for ImportStatus {
    fn active_item_changed(
        &mut self,
        _: Option<&ActiveItem>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) {
    }
}

impl ImportStatus {
    fn running(&self, text: String) -> Div {
        let button = Button::status_item("import-status", text.clone());
        let import = self.import.clone();
        let menu = Popover::menu(button, move |menu, _, _| {
            let import = import.clone();
            menu.item(MenuItem::new(
                tr!("Cancel and Keep What Came"),
                move |_, cx| {
                    import.update(cx, VaultImport::cancel);
                },
            ))
        });
        div()
            .flex()
            .items_center()
            .gap(rems_from_px(4.))
            .child(Spinner::new("import-working", text).size(rems_from_px(12.)))
            .child(menu)
    }

    fn ended(is_whole: bool) -> Div {
        let (text, icon) = if is_whole {
            (tr!("Import Finished"), IconName::Check)
        } else {
            (tr!("Import Stopped"), IconName::CircleInfo)
        };
        let button = Button::status_item("import-status", text).icon(icon);
        div().child(button.on_click(|_, window, cx| {
            let action =
                Commands::get(SHOW_RESULT, cx).map(|command| command.action().boxed_clone());
            if let Some(action) = action {
                window.dispatch_action(action, cx);
            }
        }))
    }
}

impl Render for ImportStatus {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let import = self.import.read(cx);
        let item = match (import.text(), import.last()) {
            (Some(text), _) => Some(self.running(text)),
            (None, Some((outcome, true))) => Some(Self::ended(outcome.is_whole)),
            (None, _) => None,
        };
        let item = item.map(|item| item.debug_selector(|| "import-status".to_owned()));
        div().children(item)
    }
}
