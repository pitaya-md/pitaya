use std::sync::Arc;

use gpui::{App, AppContext, Context, SharedString, Task, WeakEntity, Window};
use language::tr;
use properties::{
    BuiltInType, Collation, Label as Name, NewProperty, PropertyMap, PropertyType, PropertyTypes,
    ResolvedProperty, SuggestionIndex,
};
use property_ui::{ValueContext, property_name, type_icon};
use ui::{IconName, Label, LabelSize, ListRow, ModalKind, Tone};
use workspace::{Picker, PickerDelegate, Workspace};

use crate::{PropertiesCard, ShownCards};

const TAGS: &str = "tags";

/// Finds a property for the open note, or makes one.
pub struct AddProperty {
    note: gpui::Entity<workspace::Document>,
    context: ValueContext,
    types: Arc<PropertyTypes>,
    workspace: WeakEntity<Workspace>,
    /// What the user typed, as the name of a new property.
    name: Option<Name>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum FoundProperty {
    /// The vault has it, or other notes do.
    Known(ResolvedProperty),
    New(PropertyType),
}

impl AddProperty {
    pub fn open(workspace: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>) {
        let Some(note) = workspace.pane().read(cx).shown_note(cx) else {
            return;
        };
        let context = ValueContext::of(workspace.vault(), cx);
        let picker = Self {
            note: note.read(cx).document().clone(),
            types: context.properties.read(cx).types().clone(),
            context,
            workspace: cx.weak_entity(),
            name: None,
        };
        let picker = cx.new(|cx| Picker::new(picker, window, cx));
        workspace.open_modal(
            ModalKind::Command,
            tr!("Add a Property"),
            picker,
            window,
            cx,
        );
    }

    fn reveal(&self, key: &str, window: &mut Window, cx: &mut App) {
        let path = self.note.read(cx).path().clone();
        let focused = self.workspace.update(cx, |workspace, cx| {
            ShownCards::of(workspace.vault(), cx)
                .update(cx, |cards, cx| cards.reveal(&path, key, cx));
            PropertiesCard::enter_active(workspace, Some(key), window, cx);
        });
        focused.ok();
    }

    fn create(&self, new: NewProperty, window: &mut Window, cx: &mut App) {
        let properties = self.context.properties.clone();
        let created = properties.update(cx, |properties, cx| properties.define(new, cx));
        let this = Self {
            note: self.note.clone(),
            context: self.context.clone(),
            types: self.types.clone(),
            workspace: self.workspace.clone(),
            name: None,
        };
        window
            .spawn(cx, async move |cx| {
                let created = created.await;
                cx.update(|window, cx| match created {
                    Ok(key) => this.reveal(&key, window, cx),
                    Err(error) => {
                        this.workspace
                            .update(cx, |workspace, cx| {
                                workspace.report(
                                    tr!("The property was not added").as_str(),
                                    &error,
                                    cx,
                                );
                            })
                            .ok();
                    }
                })
                .ok();
            })
            .detach();
    }
}

fn find(
    index: &SuggestionIndex,
    own: &PropertyMap,
    query: &str,
    types: Vec<PropertyType>,
) -> Vec<FoundProperty> {
    let collation = Collation::new("und");
    let known = collation.map(|collation| {
        let known = index.suggest(query, &collation).into_iter();
        let known = known.filter(|property| !own.contains_key(property.key()));
        let known = known.filter(|property| !is_system(&property.kind()));
        known.cloned().map(FoundProperty::Known).collect()
    });
    let mut found: Vec<_> = known.unwrap_or_default();
    let is_tags = query.is_empty() || TAGS.starts_with(&query.to_lowercase());
    let has_tags = found
        .iter()
        .any(|found| matches!(found, FoundProperty::Known(property) if property.key() == TAGS));
    if is_tags && !has_tags && !own.contains_key(TAGS) {
        found.push(FoundProperty::Known(ResolvedProperty::Tags));
    }
    found.extend(types.into_iter().map(FoundProperty::New));
    found
}

fn is_system(kind: &PropertyType) -> bool {
    matches!(kind, PropertyType::BuiltIn(kind) if kind.info().read_only)
}

/// The types that a person can give to a property.
pub(crate) fn choosable_types(types: &PropertyTypes) -> impl Iterator<Item = PropertyType> {
    let tags = PropertyType::from(BuiltInType::Tags);
    let kinds = types.iter().map(|(kind, _)| kind);
    kinds.filter(move |kind| *kind != tags && !is_system(kind))
}

impl PickerDelegate for AddProperty {
    type Match = FoundProperty;

    fn placeholder(&self) -> SharedString {
        tr!("Find or name a property").into()
    }

    fn empty_text(&self, _: &str, _: &App) -> SharedString {
        tr!("No property found").into()
    }

    fn search(
        &mut self,
        query: String,
        cx: &mut Context<Picker<Self>>,
    ) -> Task<Vec<FoundProperty>> {
        self.name = Name::parse(&query).ok();
        let properties = self.context.properties.read(cx);
        let (schema, types) = (properties.schema().clone(), self.types.clone());
        let notes = self.context.index.read(cx).snapshot().cloned();
        let source = self.note.read(cx).buffer().read(cx).snapshot();
        cx.background_spawn(async move {
            let own = PropertyMap::read(&source.to_string()).unwrap_or_default();
            let notes = notes.iter().flat_map(|notes| notes.notes());
            let index = SuggestionIndex::build(&schema, notes.map(|(_, note)| note.properties()));
            let kinds = choosable_types(&types).collect();
            find(&index, &own, query.trim(), kinds)
        })
    }

    fn row(&self, index: usize, found: &FoundProperty) -> ListRow {
        let types = &*self.types;
        let (icon, label, end) = match found {
            FoundProperty::Known(property) => {
                let kind = property.kind();
                let info = types.info(&kind);
                let name = info.map_or("", |info| info.display_name).to_owned();
                (
                    type_icon(&kind, types),
                    property_name(property).to_owned(),
                    name,
                )
            }
            FoundProperty::New(kind) => {
                let info = types.info(kind);
                let kind = info.map_or_else(|| kind.name(), |info| info.display_name);
                let label = match &self.name {
                    Some(name) => tr!("Create “{name}”"),
                    None => tr!("New {kind} Property"),
                };
                (IconName::Plus, label, kind.to_owned())
            }
        };
        let end = Label::new(end).size(LabelSize::Small).tone(Tone::Muted);
        ListRow::new(index, label).icon(icon).end(end)
    }

    fn choose(&mut self, found: &FoundProperty, window: &mut Window, cx: &mut App) {
        let new = match found {
            FoundProperty::Known(ResolvedProperty::Observed { key, name, kind }) => {
                let name = Name::parse(name).or_else(|_| Name::parse(key));
                Name::parse(key).and_then(|key| {
                    Ok(NewProperty {
                        name: name?,
                        kind: (*kind).into(),
                        key: Some(key),
                    })
                })
            }
            FoundProperty::Known(property) => return self.reveal(property.key(), window, cx),
            FoundProperty::New(kind) => {
                let info = self.types.info(kind);
                let name = info.map_or_else(|| kind.name(), |info| info.display_name);
                let name = self.name.clone().map_or_else(|| Name::parse(name), Ok);
                name.map(|name| NewProperty {
                    name,
                    kind: kind.clone(),
                    key: None,
                })
            }
        };
        match new {
            Ok(new) => self.create(new, window, cx),
            Err(error) => log::error!("the property has no valid name: {error}"),
        }
    }
}
