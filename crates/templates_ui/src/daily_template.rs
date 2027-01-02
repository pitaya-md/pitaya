use gpui::{
    AppContext, Context, Entity, IntoElement, Render, SharedString, Subscription, Task, Window,
};
use language::tr;
use settings::{Field, VaultSettings};
use settings_ui::{SettingsStore, VaultConfig};
use templates::Library;
use ui::PopUpButton;

/// Chooses the template of new daily notes.
pub(crate) struct DailyTemplate {
    settings: Entity<SettingsStore<VaultSettings>>,
    library: Library,
    /// The id and the name of each template, or nothing while they are being read.
    templates: Option<Vec<(String, SharedString)>>,
    reading: Task<()>,
    _subscriptions: [Subscription; 2],
}

impl DailyTemplate {
    pub fn new(config: &Entity<VaultConfig>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let config = config.read(cx);
        let settings = config.settings.clone();
        let library = Library::new(config.vault().clone());
        let subscriptions = [
            cx.observe(&settings, |_, _, cx| cx.notify()),
            // Templates change in the window of the vault.
            cx.observe_window_activation(window, |this, window, cx| {
                if window.is_window_active() {
                    this.read(cx);
                }
            }),
        ];
        let mut this = Self {
            settings,
            library,
            templates: None,
            reading: Task::ready(()),
            _subscriptions: subscriptions,
        };
        this.read(cx);
        this
    }

    fn read(&mut self, cx: &mut Context<Self>) {
        let library = self.library.clone();
        let templates = cx.background_spawn(async move { library.templates() });
        self.reading = cx.spawn(async move |this, cx| {
            let templates = match templates.await {
                Ok(templates) => templates,
                Err(error) => {
                    log::warn!("the templates for daily notes could not be read: {error}");
                    return;
                }
            };
            let templates = templates.into_iter();
            let templates = templates.map(|template| (template.id, template.name.into()));
            let mut templates: Vec<(String, SharedString)> = templates.collect();
            templates.sort_by_cached_key(|(_, name)| name.to_lowercase());
            this.update(cx, |this, cx| {
                this.templates = Some(templates);
                cx.notify();
            })
            .ok();
        });
    }
}

impl Render for DailyTemplate {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let current = self.settings.read(cx).get().daily_notes.template.clone();
        let mut ids = vec![String::new()];
        let mut labels = vec![SharedString::from(tr!("None"))];
        for (id, name) in self.templates.iter().flatten() {
            ids.push(id.clone());
            labels.push(name.clone());
        }
        if !ids.iter().any(|id| **id == *current) {
            ids.push(current.to_string());
            labels.push(match self.templates {
                Some(_) => tr!("Not found").into(),
                None => tr!("Reading…").into(),
            });
        }
        let selected = ids.iter().position(|id| **id == *current);
        let settings = self.settings.clone();
        let info = Field::DailyNotesTemplate.info();
        PopUpButton::new(info.id, info.label, labels, selected.unwrap_or_default()).on_select(
            move |index, _, cx| {
                let Some(id) = ids.get(index).cloned() else {
                    return;
                };
                settings.update(cx, |settings, cx| {
                    settings.update(move |all| all.daily_notes.template = id.as_str().into(), cx);
                });
            },
        )
    }
}
