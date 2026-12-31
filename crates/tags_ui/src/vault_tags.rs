use std::collections::BTreeMap;

use gpui::{
    App, AppContext, Context, Entity, EntityId, EventEmitter, Global, Hsla, IntoElement, Rgba,
    Styled, Task, div,
};
use serde::{Deserialize, Serialize};
use ui::rems_from_px;
use vault::{StatePath, StatePathError};
use workspace::OpenVault;

use crate::tag_edit::{TagName, renamed};

const LOCAL_STATE: &str = "local.json";

/// The colors that a tag can have, as the user reads them and as the file has them.
pub const COLORS: [(&str, &str); 9] = [
    ("Red", "#ef4444"),
    ("Orange", "#f97316"),
    ("Yellow", "#f59e0b"),
    ("Green", "#22c55e"),
    ("Teal", "#14b8a6"),
    ("Blue", "#3b82f6"),
    ("Purple", "#a855f7"),
    ("Pink", "#ec4899"),
    ("Gray", "#78716c"),
];

#[derive(Debug, thiserror::Error)]
pub enum ColorError {
    #[error(transparent)]
    Path(#[from] StatePathError),
    #[error(transparent)]
    Vault(#[from] vault::Error),
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct LocalState {
    tag_colors: BTreeMap<String, String>,
}

/// What a vault knows about its tags besides the notes that have them.
pub struct VaultTags {
    vault: vault::Vault,
    colors: BTreeMap<String, String>,
    _load: Task<()>,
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
        let tags = cx.new(|cx| Self::new(files, cx));
        cx.default_global::<Vaults>().0.insert(id, tags.clone());
        cx.observe_release(vault, move |_, cx| {
            cx.default_global::<Vaults>().0.remove(&id);
        })
        .detach();
        tags
    }

    fn new(vault: vault::Vault, cx: &mut Context<Self>) -> Self {
        let files = vault.clone();
        let read = cx.background_spawn(async move { read(&files) });
        Self {
            vault,
            colors: BTreeMap::new(),
            _load: cx.spawn(async move |this, cx| match read.await {
                Ok(colors) => {
                    this.update(cx, |this, cx| {
                        this.colors = colors;
                        cx.notify();
                    })
                    .ok();
                }
                Err(error) => log::warn!("tags have no colors: {error}"),
            }),
        }
    }

    pub fn color(&self, tag: &str) -> Option<Hsla> {
        let color = Rgba::try_from(self.colors.get(tag)?.as_str()).ok()?;
        Some(color.into())
    }

    /// The color as the file has it, one of [`COLORS`] or another one.
    pub fn color_code(&self, tag: &str) -> Option<&str> {
        self.colors.get(tag).map(String::as_str)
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

    fn change(
        &mut self,
        cx: &mut Context<Self>,
        change: impl Fn(&mut BTreeMap<String, String>) + Send + 'static,
    ) -> Task<Result<(), ColorError>> {
        change(&mut self.colors);
        cx.notify();
        let vault = self.vault.clone();
        cx.background_spawn(async move {
            let path = StatePath::parse(LOCAL_STATE)?;
            vault.update_state(&path, |state: &mut LocalState| {
                change(&mut state.tag_colors)
            })?;
            Ok(())
        })
    }
}

fn read(vault: &vault::Vault) -> Result<BTreeMap<String, String>, ColorError> {
    let state: Option<LocalState> = vault.read_state(&StatePath::parse(LOCAL_STATE)?)?;
    Ok(state.unwrap_or_default().tag_colors)
}

/// The mark of a tag that has a color.
pub(crate) fn dot(color: Hsla) -> impl IntoElement {
    div()
        .flex_none()
        .size(rems_from_px(8.))
        .rounded_full()
        .bg(color)
}
