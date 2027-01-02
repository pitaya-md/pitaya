use gpui::{
    ClipboardItem, Context, Entity, IntoElement, ParentElement, Render, SharedString, Styled,
    Subscription, WeakEntity, Window, div,
};
use language::{Text, tr};
use settings_ui::{SettingsRow, SettingsSection};
use sync::wire::{TemplateAudience, TemplateShare, TemplateStatus};
use sync_ui::{
    VaultSync,
    form::{button, confirm},
};

use crate::TeamTemplates;

/// The templates of the vault that people outside of it can get, wherever they were published.
/// Nothing shows when there are none.
pub(crate) struct PublicTemplatesView {
    /// A strong handle would keep the vault open.
    sync: WeakEntity<VaultSync>,
    templates: WeakEntity<TeamTemplates>,
    problem: Option<SharedString>,
    is_running: bool,
    _templates: Subscription,
}

/// Whether the vault lets anything be public. Without that, the server gives its public templates to
/// nobody.
pub(crate) fn allows_public(sync: &VaultSync) -> bool {
    let overview = sync.overview();
    overview.is_some_and(|overview| overview.settings.allow_public_links)
}

pub(crate) fn status_of(share: &TemplateShare, sync: &VaultSync) -> Text {
    if !allows_public(sync) {
        return tr!("Nobody can get it while this vault does not allow public links");
    }
    match (share.audience, share.status) {
        (_, TemplateStatus::PendingReview) => tr!("The server has not checked it yet"),
        (_, TemplateStatus::Rejected) => tr!("Not in the Marketplace"),
        (TemplateAudience::Market, _) => tr!("Everyone finds it in the Marketplace of this server"),
        (_, TemplateStatus::Published) => tr!("Everyone who has the link can use it"),
    }
}

/// Why the marketplace does not have it.
pub(crate) fn refusal_of(share: &TemplateShare) -> Option<SharedString> {
    let is_refused = share.status == TemplateStatus::Rejected;
    is_refused.then(|| {
        tr!(
            "The server did not take it: {reason}",
            reason = share.review_note
        )
        .into()
    })
}

pub(crate) fn copy_link(
    share: &TemplateShare,
    sync: &VaultSync,
    is_primary: bool,
) -> Option<gpui::Div> {
    if share.status != TemplateStatus::Published || !allows_public(sync) {
        return None;
    }
    let link = sync.files()?.client().template_link(share)?;
    let id = format!("share.copy-{}", share.id);
    Some(button(
        id,
        tr!("Copy Link"),
        is_primary,
        false,
        move |_, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(link.clone()));
        },
    ))
}

impl PublicTemplatesView {
    pub fn new(
        templates: &Entity<TeamTemplates>,
        sync: WeakEntity<VaultSync>,
        cx: &mut Context<Self>,
    ) -> Self {
        templates.update(cx, TeamTemplates::ask);
        Self {
            sync,
            _templates: cx.observe(templates, |_, _, cx| cx.notify()),
            templates: templates.downgrade(),
            problem: None,
            is_running: false,
        }
    }

    fn stop(&self, id: String, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let answer = confirm(
            tr!("Stop sharing “{name}”?"),
            tr!("Nobody else can get it any more. Copies that people made stay."),
            tr!("Stop Sharing").as_str(),
            window,
            cx,
        );
        cx.spawn(async move |this, cx| {
            if answer.await {
                this.update(cx, |this, cx| this.stop_now(&id, cx)).ok();
            }
        })
        .detach();
    }

    fn stop_now(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(templates) = self.templates.upgrade().filter(|_| !self.is_running) else {
            return;
        };
        self.problem = None;
        let stopped = templates.update(cx, |templates, cx| templates.stop_shared(id, cx));
        self.is_running = true;
        cx.spawn(async move |this, cx| {
            let stopped = stopped.await;
            this.update(cx, |this, cx| {
                this.is_running = false;
                this.problem = stopped.err();
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }
}

impl Render for PublicTemplatesView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let place = div().flex().flex_col();
        let (Some(templates), Some(sync)) = (self.templates.upgrade(), self.sync.upgrade()) else {
            return place;
        };
        let shares = templates.read(cx).public();
        if shares.is_empty() {
            return place;
        }
        let rows = shares.iter().map(|share| {
            let (id, name) = (share.id.clone(), share.name.clone());
            let this = cx.weak_entity();
            let stop = button(
                format!("share.stop-{id}"),
                tr!("Stop Sharing…"),
                false,
                self.is_running,
                move |window, cx| {
                    this.update(cx, |this, cx| this.stop(id.clone(), &name, window, cx))
                        .ok();
                },
            );
            let status = status_of(share, sync.read(cx));
            let about = match share.owner_name.trim() {
                "" => status.to_string(),
                owner => tr!("By {owner}. {status}"),
            };
            SettingsRow::new(format!("public.{}", share.id), share.name.clone())
                .description(about)
                .problem(refusal_of(share))
                .children(copy_link(share, sync.read(cx), false))
                .child(stop)
        });
        let problem = self.problem.clone().map(|problem| {
            SettingsRow::new("public.problem", tr!("It is still shared")).problem(Some(problem))
        });
        let section = SettingsSection::new(tr!("Public Templates"))
            .children(rows)
            .children(problem)
            .footer(tr!("These were published for people outside of the vault."));
        place.child(section)
    }
}
