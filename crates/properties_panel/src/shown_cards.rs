use std::collections::{BTreeMap, BTreeSet};

use gpui::{App, AppContext, Context, Entity, EntityId, Global, Subscription, Task, WeakEntity};
use serde::{Deserialize, Serialize};
use vault::{StatePath, StatePathError, Vault, VaultPath};
use workspace::{OpenVault, OpenVaultEvent};

use crate::PropertiesCard;

const LOCAL_STATE: &str = "local.json";

#[derive(Debug, thiserror::Error)]
enum StateError {
    #[error(transparent)]
    Path(#[from] StatePathError),
    #[error(transparent)]
    Vault(#[from] vault::Error),
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct LocalState {
    properties_expanded: BTreeMap<String, bool>,
}

/// What a vault remembers about the cards of its notes.
pub struct ShownCards {
    vault: Vault,
    /// The notes whose card is folded. The others show their rows.
    folded: BTreeSet<VaultPath>,
    /// Properties without a value that the user added to a note, until the app closes.
    revealed: BTreeMap<VaultPath, BTreeSet<String>>,
    cards: Vec<WeakEntity<PropertiesCard>>,
    _load: Task<()>,
    _vault_events: Subscription,
}

#[derive(Default)]
struct Vaults(BTreeMap<EntityId, Entity<ShownCards>>);

impl Global for Vaults {}

impl ShownCards {
    /// Everyone who asks for the cards of a vault gets the same ones.
    pub fn of(vault: &Entity<OpenVault>, cx: &mut App) -> Entity<Self> {
        let id = vault.entity_id();
        if let Some(cards) = cx.default_global::<Vaults>().0.get(&id) {
            return cards.clone();
        }
        let cards = cx.new(|cx| Self::new(vault, cx));
        cx.default_global::<Vaults>().0.insert(id, cards.clone());
        cx.observe_release(vault, move |_, cx| {
            cx.default_global::<Vaults>().0.remove(&id);
        })
        .detach();
        cards
    }

    fn new(vault: &Entity<OpenVault>, cx: &mut Context<Self>) -> Self {
        let files = vault.read(cx).vault().clone();
        let read = {
            let files = files.clone();
            cx.background_spawn(async move { read(&files) })
        };
        Self {
            vault: files,
            folded: BTreeSet::new(),
            revealed: BTreeMap::new(),
            cards: Vec::new(),
            _load: cx.spawn(async move |this, cx| match read.await {
                Ok(folded) => {
                    this.update(cx, |this, cx| {
                        this.folded = folded;
                        cx.notify();
                    })
                    .ok();
                }
                Err(error) => log::warn!("the folded properties are not known: {error}"),
            }),
            _vault_events: cx.subscribe(vault, |this, _, event, cx| {
                if let OpenVaultEvent::Moved { from, to } = event {
                    this.follow_move(from, to, cx);
                }
            }),
        }
    }

    pub fn is_folded(&self, note: &VaultPath) -> bool {
        self.folded.contains(note)
    }

    pub fn set_folded(&mut self, note: &VaultPath, is_folded: bool, cx: &mut Context<Self>) {
        match is_folded {
            true => self.folded.insert(note.clone()),
            false => self.folded.remove(note),
        };
        cx.notify();
        let note = note.as_str().to_owned();
        self.save(cx, move |expanded| {
            match is_folded {
                true => expanded.insert(note.clone(), false),
                false => expanded.remove(&note),
            };
        });
    }

    fn follow_move(&mut self, from: &VaultPath, to: &VaultPath, cx: &mut Context<Self>) {
        if let Some(revealed) = self.revealed.remove(from) {
            self.revealed.insert(to.clone(), revealed);
        }
        if self.folded.remove(from) {
            self.folded.insert(to.clone());
            let (from, to) = (from.as_str().to_owned(), to.as_str().to_owned());
            self.save(cx, move |expanded| {
                expanded.remove(&from);
                expanded.insert(to.clone(), false);
            });
        }
        cx.notify();
    }

    fn save(
        &self,
        cx: &Context<Self>,
        change: impl Fn(&mut BTreeMap<String, bool>) + Send + 'static,
    ) {
        let vault = self.vault.clone();
        cx.background_spawn(async move {
            let saved = StatePath::parse(LOCAL_STATE)
                .map_err(StateError::from)
                .and_then(|path| {
                    let change = |state: &mut LocalState| change(&mut state.properties_expanded);
                    Ok(vault.update_state(&path, change)?)
                });
            if let Err(error) = saved {
                log::error!("the folded properties were not saved: {error}");
            }
        })
        .detach();
    }

    pub(crate) fn is_revealed(&self, note: &VaultPath, key: &str) -> bool {
        let revealed = self.revealed.get(note);
        revealed.is_some_and(|keys| keys.contains(key))
    }

    /// Shows a property in the card of a note although it has no value there.
    pub fn reveal(&mut self, note: &VaultPath, key: &str, cx: &mut Context<Self>) {
        let revealed = self.revealed.entry(note.clone()).or_default();
        revealed.insert(key.to_owned());
        cx.notify();
    }

    pub(crate) fn hide(&mut self, note: &VaultPath, key: &str, cx: &mut Context<Self>) {
        if let Some(revealed) = self.revealed.get_mut(note) {
            revealed.remove(key);
            cx.notify();
        }
    }

    pub(crate) fn add_card(&mut self, card: WeakEntity<PropertiesCard>) {
        self.cards.retain(|card| card.upgrade().is_some());
        self.cards.push(card);
    }

    pub(crate) fn cards(&self) -> impl Iterator<Item = Entity<PropertiesCard>> {
        self.cards.iter().filter_map(WeakEntity::upgrade)
    }
}

fn read(vault: &Vault) -> Result<BTreeSet<VaultPath>, StateError> {
    let state: Option<LocalState> = vault.read_state(&StatePath::parse(LOCAL_STATE)?)?;
    let expanded = state.unwrap_or_default().properties_expanded.into_iter();
    let folded = expanded.filter(|(_, is_expanded)| !is_expanded);
    Ok(folded
        .filter_map(|(note, _)| VaultPath::parse(&note).ok())
        .collect())
}
