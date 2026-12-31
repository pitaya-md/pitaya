use std::sync::Arc;

use gpui::{App, AppContext, Context, Entity, EntityId, EventEmitter, Global};
use properties::database::Preset;
use templates::{Library, SharedDatabase, SharedTemplate};
use workspace::OpenVault;

#[derive(Default)]
struct AllTemplates(Vec<(EntityId, Entity<VaultTemplates>)>);

impl Global for AllTemplates {}

/// The templates of one open vault, with those that the team shares.
pub struct VaultTemplates {
    library: Library,
    databases: Arc<[SharedDatabase]>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum TemplatesEvent {
    /// The user changed a template of the vault, and it is on disk.
    Changed,
    /// The user looks at a list of templates, so what the team shares should be up to date.
    Listed,
    /// The user wants to see who gets the shared template with this id.
    Managed(String),
    /// The user wants to see the template of the vault with this id.
    Shown(String),
    /// The user wants to make a database from a template that everyone can use.
    Offered(Arc<Preset>),
}

impl EventEmitter<TemplatesEvent> for VaultTemplates {}

impl VaultTemplates {
    pub fn of(open: &Entity<OpenVault>, cx: &mut App) -> Entity<Self> {
        let id = open.entity_id();
        let mut all = cx.default_global::<AllTemplates>().0.iter();
        if let Some((_, known)) = all.find(|(known, _)| *known == id) {
            return known.clone();
        }
        let library = Library::new(open.read(cx).vault().clone());
        let templates = cx.new(|_| Self {
            library,
            databases: Arc::default(),
        });
        let all = &mut cx.default_global::<AllTemplates>().0;
        all.push((id, templates.clone()));
        cx.observe_release(open, move |_, cx| {
            let all = &mut cx.default_global::<AllTemplates>().0;
            all.retain(|(known, _)| *known != id);
        })
        .detach();
        templates
    }

    pub fn library(&self) -> &Library {
        &self.library
    }

    /// The databases that the team shares.
    pub fn databases(&self) -> &Arc<[SharedDatabase]> {
        &self.databases
    }

    /// Replaces what the team shares.
    pub fn set_team(
        &mut self,
        templates: Arc<[SharedTemplate]>,
        databases: Arc<[SharedDatabase]>,
        cx: &mut Context<Self>,
    ) {
        self.library = self.library.clone().with_team(templates);
        self.databases = databases;
        cx.notify();
    }

    pub fn report(&mut self, event: TemplatesEvent, cx: &mut Context<Self>) {
        cx.emit(event);
    }
}
