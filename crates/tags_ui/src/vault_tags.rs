use std::collections::BTreeMap;

use gpui::{
    App, AppContext, Context, Entity, EntityId, EventEmitter, Global, Hsla, IntoElement, Rgba,
    Styled, Subscription, Task, div,
};
use tags::{ColorError, TagColors, change_colors, holds_colors, may_change_colors, read_colors};
use ui::rems_from_px;
use vault::VaultEvent;
use workspace::{OpenVault, OpenVaultEvent};

use crate::tag_edit::{TagName, renamed};

/// What a vault knows about its tags besides the notes that have them.
pub struct VaultTags {
    vault: vault::Vault,
    colors: TagColors,
    load: Task<()>,
    _vault_events: Subscription,
}

/// A tag and those below it have another name in every note.
pub struct TagRenamed {
    pub from: String,
    pub to: String,
}

impl EventEmitter<TagRenamed> for VaultTags {}

#[derive(Default)]
struct Vaults(BTreeMap<EntityId, Entity<VaultTags>>);

impl Global for Vaults {}

impl VaultTags {
    /// Everyone who asks for the tags of a vault gets the same ones.
    pub fn of(vault: &Entity<OpenVault>, cx: &mut App) -> Entity<Self> {
        let id = vault.entity_id();
        if let Some(tags) = cx.default_global::<Vaults>().0.get(&id) {
            return tags.clone();
        }
        let files = vault.read(cx).vault().clone();
        let tags = cx.new(|cx| Self::new(vault, files, cx));
        cx.default_global::<Vaults>().0.insert(id, tags.clone());
        cx.observe_release(vault, move |_, cx| {
            cx.default_global::<Vaults>().0.remove(&id);
        })
        .detach();
        tags
    }

    fn new(open: &Entity<OpenVault>, vault: vault::Vault, cx: &mut Context<Self>) -> Self {
        let vault_events = cx.subscribe(open, |this, _, event, cx| {
            if let OpenVaultEvent::Vault(event) = event
                && let VaultEvent::ConfigChanged(paths) = &**event
                && paths.iter().any(holds_colors)
            {
                this.reload(cx);
            }
        });
        let mut this = Self {
            vault,
            colors: TagColors::new(),
            load: Task::ready(()),
            _vault_events: vault_events,
        };
        this.reload(cx);
        this
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let vault = self.vault.clone();
        let read = cx.background_spawn(async move { read_colors(&vault) });
        self.load = cx.spawn(async move |this, cx| match read.await {
            Ok(colors) => {
                this.update(cx, |this, cx| {
                    this.colors = colors;
                    cx.notify();
                })
                .ok();
            }
            Err(error) => log::warn!("the colors of the tags were not read: {error}"),
        });
    }

    pub fn color(&self, tag: &str) -> Option<Hsla> {
        let color = Rgba::try_from(self.colors.get(tag)?.as_str()).ok()?;
        Some(color.into())
    }

    /// The color as the file has it, one of [`tags::COLORS`] or another one.
    pub fn color_code(&self, tag: &str) -> Option<&str> {
        self.colors.get(tag).map(String::as_str)
    }

    /// Whether this person may choose colors, which count for everyone in the vault.
    pub fn may_change_colors(&self) -> bool {
        may_change_colors(&self.vault)
    }

    pub fn set_color(
        &mut self,
        tag: &str,
        color: Option<&str>,
        cx: &mut Context<Self>,
    ) -> Task<Result<(), ColorError>> {
        let (tag, color) = (tag.to_owned(), color.map(str::to_owned));
        self.change(cx, move |colors| {
            match &color {
                Some(color) => colors.insert(tag.clone(), color.clone()),
                None => colors.remove(&tag),
            };
        })
    }

    /// Moves the colors to the new names and tells the pages of the tag. A color that the new name
    /// has already stays.
    pub(crate) fn renamed(
        &mut self,
        from: &str,
        to: &TagName,
        cx: &mut Context<Self>,
    ) -> Task<Result<(), ColorError>> {
        let (from, to) = (from.to_owned(), to.key());
        cx.emit(TagRenamed {
            from: from.clone(),
            to: to.clone(),
        });
        if !self.may_change_colors() {
            return Task::ready(Ok(()));
        }
        self.change(cx, move |colors| {
            let moved: Vec<_> = colors
                .keys()
                .filter_map(|tag| Some((tag.clone(), renamed(tag, &from, &to)?)))
                .collect();
            for (old, new) in moved {
                if let Some(color) = colors.remove(&old) {
                    colors.entry(new).or_insert(color);
                }
            }
        })
    }

    /// What is on the disk comes back when the change was not kept.
    fn change(
        &mut self,
        cx: &mut Context<Self>,
        change: impl Fn(&mut TagColors) + Send + 'static,
    ) -> Task<Result<(), ColorError>> {
        change(&mut self.colors);
        cx.notify();
        let vault = self.vault.clone();
        let changed = cx.background_spawn(async move { change_colors(&vault, change) });
        cx.spawn(async move |this, cx| {
            let result = changed.await;
            this.update(cx, |this, cx| this.reload(cx)).ok();
            result.map(drop)
        })
    }
}

/// The mark of a tag that has a color.
pub(crate) fn dot(color: Hsla) -> impl IntoElement {
    div()
        .flex_none()
        .size(rems_from_px(8.))
        .rounded_full()
        .bg(color)
}
