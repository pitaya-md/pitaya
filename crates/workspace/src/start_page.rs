use std::rc::Rc;

use gpui::{AnyView, App, Global, SharedString, Window};

type Open = dyn Fn(Option<SharedString>, &mut Window, &mut App) -> AnyView;

/// Makes what a window shows while it has no vault. The page opens one with
/// [`open_vault`](crate::open_vault).
#[derive(Clone)]
pub struct StartPage(Rc<Open>);

impl Global for StartPage {}

impl StartPage {
    /// `open` gets the reason why the vault of the window did not open, if there was one.
    pub fn set(
        open: impl Fn(Option<SharedString>, &mut Window, &mut App) -> AnyView + 'static,
        cx: &mut App,
    ) {
        cx.set_global(Self(Rc::new(open)));
    }

    pub(crate) fn open(
        failure: Option<SharedString>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyView> {
        let page = cx.try_global::<Self>()?.clone();
        Some((page.0)(failure, window, cx))
    }
}
