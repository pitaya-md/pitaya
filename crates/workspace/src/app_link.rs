use std::{borrow::Cow, fmt, sync::Arc};

use gpui::{App, Global};
use language::tr;
use ui::{Alert, AlertButton, ButtonRole, show_alert};
use url::Url;

use crate::{
    registry::{Registered, Registry},
    shell::{Shell, reopen_windows, shells},
};

/// The app for trying a change has its own scheme, so that it takes no links from an installed Pitaya.
const SCHEMES: [&str; 2] = ["pitaya", "pitaya-preview"];

/// An address that opens the app, such as `pitaya://sync/checkout-complete`. Any website can make
/// one, so it is a wish and never a permission: what it leads to asks the person before it changes
/// something or sends a secret.
pub struct AppLink(Url);

/// Only the kind, because links carry secrets.
impl fmt::Debug for AppLink {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "AppLink({}…)", self.kind())
    }
}

impl AppLink {
    /// Whether a text is meant as a link, also when it is damaged. It is never the path of a vault,
    /// because it can carry a secret.
    pub fn is_one(text: &str) -> bool {
        let scheme = text.split_once(':').map(|(scheme, _)| scheme.trim());
        scheme.is_some_and(|scheme| SCHEMES.iter().any(|own| own.eq_ignore_ascii_case(scheme)))
    }

    pub fn parse(text: &str) -> Option<Self> {
        let address = Url::parse(text).ok()?;
        SCHEMES.contains(&address.scheme()).then_some(Self(address))
    }

    /// What comes right after `pitaya://`.
    pub fn kind(&self) -> &str {
        self.0.host_str().unwrap_or_default()
    }

    /// What comes between the kind and the parameters, without the first slash.
    pub fn path(&self) -> &str {
        self.0.path().trim_start_matches('/')
    }

    /// What comes after the `#`, which can be a key that no server may get.
    pub fn fragment(&self) -> Option<&str> {
        self.0.fragment()
    }

    /// Nothing when the parameter is empty.
    pub fn parameter(&self, name: &str) -> Option<Cow<'_, str>> {
        let mut pairs = self.0.query_pairs();
        let (_, value) = pairs.find(|(key, _)| key == name)?;
        (!value.trim().is_empty()).then_some(value)
    }
}

type Open = dyn Fn(&AppLink, &mut App) -> bool;

/// What the links of one kind do. The id is the kind.
pub struct AppLinkKind {
    id: Arc<str>,
    open: Box<Open>,
}

/// Every kind of link that the app opens.
pub type AppLinkKinds = Registry<AppLinkKind>;

impl Registered for AppLinkKind {
    fn id(&self) -> &Arc<str> {
        &self.id
    }
}

impl AppLinkKind {
    /// `open` returns whether it understood the link.
    pub fn new(
        id: impl Into<Arc<str>>,
        open: impl Fn(&AppLink, &mut App) -> bool + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            open: Box::new(open),
        }
    }
}

/// Links that came while there was no window. What they show belongs on top of the first one.
#[derive(Default)]
struct Waiting(Vec<String>);

impl Global for Waiting {}

/// Brings the app to the front and opens a link that the system gave to it.
pub fn open_app_link(text: &str, cx: &mut App) {
    cx.activate(true);
    let shells = shells(cx);
    let Some(shell) = shells.first() else {
        cx.default_global::<Waiting>().0.push(text.to_owned());
        reopen_windows(cx);
        return;
    };
    if cx.active_window().is_none()
        && let Err(error) = shell.update(cx, |_, window, _| window.activate_window())
    {
        log::error!("a window could not come to the front: {error:#}");
    }
    open(text, cx);
}

/// Call it when a window is made. The links open after it.
pub(crate) fn open_waiting(cx: &mut App) {
    let links = std::mem::take(&mut cx.default_global::<Waiting>().0);
    if !links.is_empty() {
        cx.defer(move |cx| links.iter().for_each(|link| open(link, cx)));
    }
}

fn open(text: &str, cx: &mut App) {
    let link = AppLink::parse(text);
    if link.as_ref().is_some_and(|link| link.kind().is_empty()) {
        return;
    }
    let is_open = link.as_ref().is_some_and(|link| {
        let kind = AppLinkKinds::get(link.kind(), cx).cloned();
        kind.is_some_and(|kind| (kind.open)(link, cx))
    });
    if !is_open {
        log::warn!("a link cannot be opened: {link:?}");
        say_that_it_is_unknown(cx);
    }
}

/// Whether the message below shows. A website can open many links at once.
#[derive(Default)]
struct IsSaid(bool);

impl Global for IsSaid {}

fn say_that_it_is_unknown(cx: &mut App) {
    if cx.default_global::<IsSaid>().0 {
        return;
    }
    let active = cx.active_window().and_then(|window| window.downcast());
    let Some(shell) = active.or_else(|| shells(cx).into_iter().next()) else {
        return;
    };
    let alert = Alert {
        title: tr!("This link cannot be opened").into(),
        message: tr!("It is damaged, or it needs another version of Pitaya.").into(),
        buttons: vec![AlertButton {
            label: tr!("OK").into(),
            role: ButtonRole::Cancel,
        }],
    };
    let shown = shell.update(cx, |_: &mut Shell, window, cx| {
        window.activate_window();
        show_alert(&alert, window, cx)
    });
    match shown {
        Ok(answer) => {
            cx.set_global(IsSaid(true));
            cx.spawn(async move |cx| {
                answer.await;
                cx.update(|cx| cx.set_global(IsSaid(false)));
            })
            .detach();
        }
        Err(error) => log::error!("the window for a message is gone: {error:#}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_is_read_and_never_logged() {
        let link = AppLink::parse("pitaya://reset-password?token=a%2Bb&server=").unwrap();
        assert_eq!(link.kind(), "reset-password");
        assert_eq!(link.parameter("token").as_deref(), Some("a+b"));
        assert_eq!(link.parameter("server"), None);
        assert_eq!(format!("{link:?}"), "AppLink(reset-password…)");
        let link = AppLink::parse("pitaya://sync/checkout-complete").unwrap();
        assert_eq!((link.kind(), link.path()), ("sync", "checkout-complete"));
        assert_eq!(AppLink::parse("pitaya://").unwrap().kind(), "");
        for other in [
            "https://sync/checkout-complete",
            "file:///etc/hosts",
            "sync",
        ] {
            assert!(AppLink::parse(other).is_none(), "{other}");
            assert!(!AppLink::is_one(other), "{other}");
        }
        assert!(AppLink::is_one("Pitaya://[reset-password?token=a"));
        assert!(AppLink::parse("pitaya-preview://sync/checkout-complete").is_some());
    }
}
