use gpui::{
    AnyElement, AnyWindowHandle, App, AppContext, Context, Entity, IntoElement, ParentElement,
    SharedString, Styled, Task, WeakEntity, Window, div,
};
use jiff::Zoned;
use language::tr;
use templates::{Library, NoteRequest, Template, TemplateError, group_templates};
use ui::{ListRow, ModalKind, ThemeContext, rems_from_px};
use workspace::{Picker, PickerDelegate, Workspace};

use crate::{
    NoteLook, TemplatesEvent, VaultTemplates,
    actions::{insert_template, library, new_note},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purpose {
    NewNote,
    /// Puts the text of the template into the open note.
    Insert,
}

/// Finds a template by its name. The ones that were used last come first.
pub struct TemplateChoice {
    purpose: Purpose,
    library: Library,
    has_team: bool,
    workspace: WeakEntity<Workspace>,
    window: AnyWindowHandle,
    /// How a note from the selected template starts.
    look: Option<Entity<NoteLook>>,
    looking: Task<()>,
    shows_preview: bool,
}

pub struct FoundTemplate {
    template: Template,
    /// The name of the group that starts with it.
    heading: Option<SharedString>,
}

impl TemplateChoice {
    pub fn open(
        purpose: Purpose,
        workspace: &mut Workspace,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) {
        if purpose == Purpose::Insert && workspace.pane().read(cx).active_note().is_none() {
            return;
        }
        let store = VaultTemplates::of(workspace.vault(), cx);
        store.update(cx, |store, cx| store.report(TemplatesEvent::Listed, cx));
        let choice = Self {
            purpose,
            library: library(workspace, cx),
            has_team: workspace.vault().read(cx).settings(cx).templates.show_team,
            workspace: cx.weak_entity(),
            window: window.window_handle(),
            look: None,
            looking: Task::ready(()),
            shows_preview: true,
        };
        let label = choice.placeholder();
        let picker = cx.new(|cx| {
            cx.observe_in(
                &store,
                window,
                |picker: &mut Picker<Self>, store, window, cx| {
                    picker.delegate_mut().library = store.read(cx).library().clone();
                    picker.refresh(window, cx);
                },
            )
            .detach();
            Picker::new(choice, window, cx)
        });
        workspace.open_modal(ModalKind::Command, label, picker, window, cx);
    }
}

fn find(
    library: &Library,
    query: &str,
    has_team: bool,
) -> Result<Vec<FoundTemplate>, TemplateError> {
    let templates = library.all_templates()?;
    let groups = group_templates(&templates, query, true, has_team);
    let found = groups.into_iter().flat_map(|group| {
        let label = SharedString::from(group.label);
        let templates = group.templates.into_iter().enumerate();
        templates.map(move |(index, template)| FoundTemplate {
            template: template.clone(),
            heading: (index == 0).then(|| label.clone()),
        })
    });
    Ok(found.collect())
}

impl PickerDelegate for TemplateChoice {
    type Match = FoundTemplate;

    fn placeholder(&self) -> SharedString {
        match self.purpose {
            Purpose::NewNote => tr!("New note from a template"),
            Purpose::Insert => tr!("Insert a template"),
        }
        .into()
    }

    fn empty_text(&self, query: &str, _: &App) -> SharedString {
        match query {
            "" => {
                tr!("There is no template yet. Save Note as Template makes one from the open note")
            }
            _ => tr!("No template has this name"),
        }
        .into()
    }

    fn search(
        &mut self,
        query: String,
        cx: &mut Context<Picker<Self>>,
    ) -> Task<Vec<FoundTemplate>> {
        let (library, has_team) = (self.library.clone(), self.has_team);
        let found = cx.background_spawn(async move { find(&library, &query, has_team) });
        let workspace = self.workspace.clone();
        cx.spawn(async move |_, cx| match found.await {
            Ok(found) => found,
            Err(error) => {
                let failure = tr!("The templates could not be read");
                workspace
                    .update(cx, |workspace, cx| {
                        workspace.report(failure.as_str(), &error, cx)
                    })
                    .ok();
                Vec::new()
            }
        })
    }

    fn row(&self, index: usize, found: &FoundTemplate) -> ListRow {
        ListRow::new(index, found.template.name.clone())
    }

    fn heading(&self, found: &FoundTemplate) -> Option<SharedString> {
        found.heading.clone()
    }

    fn shows_preview(&self) -> Option<bool> {
        Some(self.shows_preview)
    }

    fn set_shows_preview(&mut self, shows: bool, _: &mut App) {
        self.shows_preview = shows;
    }

    fn selected(&mut self, found: Option<&FoundTemplate>, cx: &mut Context<Picker<Self>>) {
        let Some(found) = found else {
            (self.look, self.looking) = (None, Task::ready(()));
            return;
        };
        let (library, template, window) =
            (self.library.clone(), found.template.clone(), self.window);
        let name = template.name.clone();
        let read = cx.background_spawn(async move {
            library.preview(&template, &NoteRequest::default(), &Zoned::now())
        });
        self.looking = cx.spawn(async move |this, cx| {
            let preview = read.await;
            let preview = preview.inspect_err(|error| {
                log::debug!("a template has no preview: {error}");
            });
            window
                .update(cx, |_, window, cx| {
                    let look = preview.ok().map(|preview| {
                        cx.new(|cx| NoteLook::new(name, &preview.content, window, cx))
                    });
                    this.update(cx, |this, cx| {
                        this.delegate_mut().look = look;
                        cx.notify();
                    })
                    .ok();
                })
                .ok();
        });
    }

    fn preview(&self, cx: &App) -> Option<AnyElement> {
        let theme = cx.theme();
        let look = div()
            .p(rems_from_px(14.))
            .rounded(theme.metrics.radius)
            .bg(theme.colors.background)
            .child(self.look.clone()?);
        Some(look.into_any_element())
    }

    fn choose(&mut self, found: &FoundTemplate, window: &mut Window, cx: &mut App) {
        let template = found.template.clone();
        let purpose = self.purpose;
        self.workspace
            .update(cx, |workspace, cx| match purpose {
                Purpose::NewNote => new_note(template, workspace, window, cx),
                Purpose::Insert => insert_template(template, workspace, window, cx),
            })
            .ok();
    }
}
