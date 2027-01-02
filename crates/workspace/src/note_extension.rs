use std::{rc::Rc, sync::Arc};

use editor::LayerId;
use gpui::{AnyEntity, App, Context, Entity, Subscription, WeakEntity, Window};
use markdown_ui::{LivePreview, NoteEditor};

use crate::{
    document::Document,
    open_vault::OpenVault,
    registry::{Registered, Registry},
    workspace_view::Workspace,
};

/// Above the decorations of Live Preview, so that an extension can draw a block in its place.
const LAYER_PRIORITY: i32 = 10;

/// A note that shows, for an extension to draw in and to suggest text for.
#[derive(Clone)]
pub struct ShownNote {
    /// The view around the text, which takes [`NoteEditor::add_suggestions`].
    pub writing: Entity<NoteEditor>,
    pub preview: Entity<LivePreview>,
    pub document: Entity<Document>,
    pub vault: Entity<OpenVault>,
    pub workspace: WeakEntity<Workspace>,
    /// The decorations of the extension. The layer goes away together with it.
    pub layer: LayerId,
}

type Attach = dyn Fn(ShownNote, &mut Window, &mut App) -> AnyEntity;

/// Something that adds to every note, such as the code blocks of plugins.
pub struct NoteExtension {
    id: Arc<str>,
    is_for_any_file: bool,
    attach: Box<Attach>,
}

/// Everything that adds to notes.
pub type NoteExtensions = Registry<NoteExtension>;

impl Registered for NoteExtension {
    fn id(&self) -> &Arc<str> {
        &self.id
    }
}

impl NoteExtension {
    /// `attach` runs for each note that shows. What it returns lives as long as the note shows and
    /// the extension is registered.
    pub fn new<T: 'static>(
        id: impl Into<Arc<str>>,
        attach: impl Fn(ShownNote, &mut Window, &mut App) -> Entity<T> + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            is_for_any_file: false,
            attach: Box::new(move |note, window, cx| attach(note, window, cx).into()),
        }
    }

    /// Says that it also adds to files that are in no vault, whose [`Document::path`] leads nowhere.
    pub fn for_any_file(mut self) -> Self {
        self.is_for_any_file = true;
        self
    }
}

struct Attached {
    extension: Rc<NoteExtension>,
    layer: LayerId,
    _state: AnyEntity,
}

/// Keeps the extensions of one shown note in step with [`NoteExtensions`]. Every view that shows a
/// note through a [`LivePreview`] holds one.
pub struct AttachedExtensions {
    writing: Entity<NoteEditor>,
    preview: Entity<LivePreview>,
    document: Entity<Document>,
    vault: Entity<OpenVault>,
    workspace: WeakEntity<Workspace>,
    attached: Vec<Attached>,
    _subscription: Subscription,
}

impl AttachedExtensions {
    pub fn new(
        writing: Entity<NoteEditor>,
        preview: Entity<LivePreview>,
        document: Entity<Document>,
        vault: Entity<OpenVault>,
        workspace: WeakEntity<Workspace>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut this = Self {
            writing,
            preview,
            document,
            vault,
            workspace,
            attached: Vec::new(),
            _subscription: cx.observe_global_in::<NoteExtensions>(window, Self::follow_registry),
        };
        this.follow_registry(window, cx);
        this
    }

    fn follow_registry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut extensions = NoteExtensions::all(cx).to_vec();
        if self.document.read(cx).outside().is_some() {
            extensions.retain(|extension| extension.is_for_any_file);
        }
        let is_registered = |attached: &mut Attached| {
            let mut extensions = extensions.iter();
            extensions.any(|extension| Rc::ptr_eq(extension, &attached.extension))
        };
        let editor = self.preview.read(cx).editor().clone();
        for removed in self
            .attached
            .extract_if(.., |attached| !is_registered(attached))
        {
            editor.update(cx, |editor, cx| {
                editor.remove_decoration_layer(removed.layer, cx);
            });
        }
        for extension in extensions {
            let is_attached = |attached: &Attached| Rc::ptr_eq(&attached.extension, &extension);
            if self.attached.iter().any(is_attached) {
                continue;
            }
            let layer = editor.update(cx, |editor, _| editor.add_decoration_layer(LAYER_PRIORITY));
            let note = ShownNote {
                writing: self.writing.clone(),
                preview: self.preview.clone(),
                document: self.document.clone(),
                vault: self.vault.clone(),
                workspace: self.workspace.clone(),
                layer,
            };
            let state = (extension.attach)(note, window, cx);
            self.attached.push(Attached {
                extension,
                layer,
                _state: state,
            });
        }
    }
}
