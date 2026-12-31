use std::{collections::BTreeMap, sync::Arc};

use gpui::{
    App, AppContext, Context, Entity, EntityId, Global, SharedString, Subscription, Task,
    WeakEntity,
};
use jiff::Timestamp;
use properties::{
    Authors, Collation, Factory, Label, NewProperty, NoteStamps, PropertyDefinition, PropertyId,
    PropertyOption, PropertyType, PropertyTypes, ResolvedProperty, SchemaError, VaultSchema,
};
use serde::{Deserialize, Serialize};
use serde_json::Value as Json;
use uuid::Uuid;
use vault::{StatePath, StatePathError, Vault, VaultEvent, VaultPath};
use workspace::{ChangeWait, OpenVault, OpenVaultEvent};

use crate::PropertyEditError;

const SCHEMA: &str = "schema/properties.json";

#[derive(Debug, thiserror::Error)]
pub enum VaultSchemaError {
    #[error(transparent)]
    Path(#[from] StatePathError),
    #[error(transparent)]
    Vault(#[from] vault::Error),
    #[error(transparent)]
    Schema(#[from] SchemaError),
}

/// The whole file, so that an edit sees what other programs wrote.
#[derive(Serialize, Deserialize)]
#[serde(transparent)]
struct SchemaFile(Json);

impl Default for SchemaFile {
    fn default() -> Self {
        Self(serde_json::json!({ "version": 1, "properties": [] }))
    }
}

impl SchemaFile {
    fn schema(&self, types: &PropertyTypes) -> Result<VaultSchema, SchemaError> {
        VaultSchema::parse(&self.0.to_string(), types)
    }

    fn edit<R>(
        &mut self,
        types: &PropertyTypes,
        edit: impl FnOnce(&mut VaultSchema, &PropertyTypes, &mut Factory<'_>) -> Result<R, SchemaError>,
    ) -> Result<(VaultSchema, R), SchemaError> {
        let mut schema = self.schema(types)?;
        let mut factory = Factory {
            new_id: &mut Uuid::new_v4,
            now: Timestamp::now().into(),
        };
        let result = edit(&mut schema, types, &mut factory)?;
        self.0 = serde_json::from_str(&schema.to_json()?)?;
        Ok((schema, result))
    }
}

/// Reads the properties that the vault defines. A vault without the file defines none.
pub fn read_schema(vault: &Vault, types: &PropertyTypes) -> Result<VaultSchema, VaultSchemaError> {
    let file: Option<SchemaFile> = vault.read_state(&StatePath::parse(SCHEMA)?)?;
    Ok(file.unwrap_or_default().schema(types)?)
}

/// The properties that a vault defines, for everything that shows or changes them.
pub struct VaultProperties {
    vault: Vault,
    open: WeakEntity<OpenVault>,
    schema: Arc<VaultSchema>,
    types: Arc<PropertyTypes>,
    authors: Arc<Authors>,
    problem: Option<SharedString>,
    collation: Option<Arc<Collation>>,
    load: Task<()>,
    _vault_events: Subscription,
}

#[derive(Default)]
struct Vaults(BTreeMap<EntityId, Entity<VaultProperties>>);

impl Global for Vaults {}

/// Reads the properties of every vault as soon as it opens, because the app writes some of them into
/// notes that nobody looks at.
pub(crate) fn follow_vaults(cx: &mut App) {
    if cx.has_global::<Vaults>() {
        return;
    }
    cx.set_global(Vaults::default());
    cx.observe_new::<OpenVault>(|open, _, cx| {
        let entity = cx.entity();
        // A window that opens with the vault may have asked for them already.
        if !cx.global::<Vaults>().0.contains_key(&entity.entity_id()) {
            VaultProperties::start(&entity, open.vault().clone(), cx);
        }
    })
    .detach();
}

impl VaultProperties {
    /// Everyone who asks for the properties of a vault gets the same ones.
    pub fn of(vault: &Entity<OpenVault>, cx: &mut App) -> Entity<Self> {
        let id = vault.entity_id();
        if let Some(properties) = cx.default_global::<Vaults>().0.get(&id) {
            return properties.clone();
        }
        Self::start(vault, vault.read(cx).vault().clone(), cx)
    }

    fn start(open: &Entity<OpenVault>, vault: Vault, cx: &mut App) -> Entity<Self> {
        let id = open.entity_id();
        let properties = cx.new(|cx| Self::new(open, vault, cx));
        cx.default_global::<Vaults>()
            .0
            .insert(id, properties.clone());
        cx.observe_release(open, move |_, cx| {
            cx.default_global::<Vaults>().0.remove(&id);
        })
        .detach();
        properties
    }

    fn new(open: &Entity<OpenVault>, vault: Vault, cx: &mut Context<Self>) -> Self {
        let vault_events = cx.subscribe(open, |this, _, event, cx| {
            if let OpenVaultEvent::Vault(event) = event
                && let VaultEvent::ConfigChanged(paths) = &**event
                && is_schema_in(paths)
            {
                this.reload(cx);
            }
        });
        let collation = Collation::new("und");
        if let Err(error) = &collation {
            log::error!("options are not sorted: {error}");
        }
        let mut this = Self {
            vault,
            open: open.downgrade(),
            schema: Arc::default(),
            types: Arc::default(),
            authors: Arc::default(),
            problem: None,
            collation: collation.map(Arc::new).ok(),
            load: Task::ready(()),
            _vault_events: vault_events,
        };
        this.reload(cx);
        this
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let (vault, types) = (self.vault.clone(), self.types.clone());
        let read = cx.background_spawn(async move { read_schema(&vault, &types) });
        self.load = cx.spawn(async move |this, cx| {
            let read = read.await;
            this.update(cx, |this, cx| {
                match read {
                    Ok(schema) => {
                        this.schema = Arc::new(schema);
                        this.problem = None;
                        this.give_stamps(cx);
                    }
                    Err(error) => this.problem = Some(error.to_string().into()),
                }
                cx.notify();
            })
            .ok();
        });
    }

    pub fn schema(&self) -> &Arc<VaultSchema> {
        &self.schema
    }

    pub fn types(&self) -> &Arc<PropertyTypes> {
        &self.types
    }

    /// The built-in types and those of the plugins that are active now.
    pub fn set_types(&mut self, types: PropertyTypes, cx: &mut Context<Self>) {
        self.types = Arc::new(types);
        self.reload(cx);
        cx.notify();
    }

    pub fn authors(&self) -> &Arc<Authors> {
        &self.authors
    }

    /// Who can be the author of a note, once the vault syncs.
    pub fn set_authors(&mut self, authors: Authors, cx: &mut Context<Self>) {
        self.authors = Arc::new(authors);
        self.give_stamps(cx);
        cx.notify();
    }

    fn give_stamps(&self, cx: &mut Context<Self>) {
        let stamps = NoteStamps {
            schema: self.schema.clone(),
            author: self.authors.current(),
        };
        self.open.update(cx, |open, _| open.set_stamps(stamps)).ok();
    }

    /// Why the file of the schema cannot be read. The last schema that could be stays.
    pub fn problem(&self) -> Option<&SharedString> {
        self.problem.as_ref()
    }

    /// Changes the schema on the disk and then here. `edit` runs again when another program
    /// changed the file meanwhile.
    pub fn change<R: Send + 'static>(
        &mut self,
        edit: impl Fn(&mut VaultSchema, &PropertyTypes, &mut Factory<'_>) -> Result<R, SchemaError>
        + Send
        + 'static,
        cx: &mut Context<Self>,
    ) -> Task<Result<R, VaultSchemaError>> {
        let (vault, types) = (self.vault.clone(), self.types.clone());
        let change = self.open.update(cx, |open, _| {
            open.begin_change("Properties", ChangeWait::Disk)
        });
        let changed = cx.background_spawn(async move {
            let path = StatePath::parse(SCHEMA)?;
            let changed =
                vault.update_state(&path, |file: &mut SchemaFile| file.edit(&types, &edit))?;
            Ok::<_, VaultSchemaError>(changed?)
        });
        cx.spawn(async move |this, cx| {
            let (schema, result) = match changed.await {
                Ok(changed) => changed,
                Err(error) => {
                    if let Ok(change) = change {
                        change.fail();
                    }
                    return Err(error);
                }
            };
            this.update(cx, |this, cx| {
                this.schema = Arc::new(schema);
                this.problem = None;
                this.give_stamps(cx);
                cx.notify();
            })
            .ok();
            Ok(result)
        })
    }

    /// Changes one definition.
    pub fn change_property<R: Send + 'static>(
        &mut self,
        id: PropertyId,
        edit: impl Fn(&mut PropertyDefinition, &mut Factory<'_>) -> R + Send + 'static,
        cx: &mut Context<Self>,
    ) -> Task<Result<R, VaultSchemaError>> {
        self.change(
            move |schema, types, factory| {
                update(schema, types, &id, |definition| edit(definition, factory))
            },
            cx,
        )
    }

    /// Defines a property, under the first free name when another one has its name. Answers its key.
    pub fn define(
        &mut self,
        new: NewProperty,
        cx: &mut Context<Self>,
    ) -> Task<Result<String, VaultSchemaError>> {
        self.change(
            move |schema, types, factory| {
                let new = NewProperty {
                    name: free_name(&new.name, schema),
                    ..new.clone()
                };
                let definition = PropertyDefinition::new(new, schema, types, factory);
                let key = definition.key.to_string();
                schema.add(definition, types)?;
                Ok(key)
            },
            cx,
        )
    }

    /// Changes the type of a property. One that only notes have gets a definition with it.
    pub fn set_kind(
        &mut self,
        property: &ResolvedProperty,
        kind: PropertyType,
        cx: &mut Context<Self>,
    ) -> Task<Result<(), PropertyEditError>> {
        match property {
            ResolvedProperty::Defined(definition) => {
                let types = self.types.clone();
                let change = move |definition: &mut PropertyDefinition, _: &mut Factory<'_>| {
                    definition.change_kind(kind.clone(), &types);
                };
                let changed = self.change_property(definition.id.clone(), change, cx);
                cx.spawn(async move |_, _| Ok(changed.await?))
            }
            ResolvedProperty::Observed { key, name, .. } => {
                let names = Label::parse(key).map(|key| {
                    let name = Label::parse(name).unwrap_or_else(|_| key.clone());
                    (key, name)
                });
                let (key, name) = match names {
                    Ok(names) => names,
                    Err(error) => return Task::ready(Err(error.into())),
                };
                let new = NewProperty {
                    name,
                    kind,
                    key: Some(key),
                };
                let defined = self.define(new, cx);
                cx.spawn(async move |_, _| Ok(defined.await.map(drop)?))
            }
            ResolvedProperty::Tags | ResolvedProperty::List { .. } => Task::ready(Ok(())),
        }
    }

    /// The order of names. Nothing when the system has no data for it.
    pub fn collation(&self) -> Option<&Arc<Collation>> {
        self.collation.as_ref()
    }

    /// The options in the order that the user chose for them.
    pub fn sorted_options<'a>(
        &self,
        definition: &'a PropertyDefinition,
    ) -> Vec<&'a PropertyOption> {
        match &self.collation {
            Some(collation) => definition.sorted_options(collation),
            None => definition.options().iter().collect(),
        }
    }
}

/// The name, or the first one with a number that no property has.
fn free_name(name: &Label, schema: &VaultSchema) -> Label {
    let is_taken = |name: &str| {
        let mut properties = schema.properties().iter();
        properties.any(|known| known.name.as_str().to_lowercase() == name.to_lowercase())
    };
    let numbered = (2..).map(|number| format!("{name} {number}"));
    let mut names = std::iter::once(name.to_string()).chain(numbered);
    let free = names.find(|name| !is_taken(name));
    free.and_then(|free| Label::parse(&free).ok())
        .unwrap_or_else(|| name.clone())
}

/// Puts a changed definition in the place of the one with its id.
fn update<R>(
    schema: &mut VaultSchema,
    types: &PropertyTypes,
    id: &PropertyId,
    edit: impl FnOnce(&mut PropertyDefinition) -> R,
) -> Result<R, SchemaError> {
    let definition = schema.by_id(id);
    let definition = definition.ok_or_else(|| SchemaError::MissingProperty(id.clone()))?;
    let mut definition = PropertyDefinition::clone(definition);
    let result = edit(&mut definition);
    schema.update(definition, types)?;
    Ok(result)
}

fn is_schema_in(paths: &[VaultPath]) -> bool {
    let schema = StatePath::parse(SCHEMA);
    schema.is_ok_and(|schema| {
        let schema = schema.as_vault_path();
        paths.iter().any(|path| schema.is_within(path))
    })
}
