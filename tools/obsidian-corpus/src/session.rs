//! One running plugin, what it did so far, and the things that a user does to it.

use std::{
    fs,
    path::Path,
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use plugin_host::{
    Command, ConsoleLevel, DomEvent, FormFactor, HostEvent, Leaf, Limits, Manifest, MemoryHost,
    OperatingSystem, Permissions, Platform, Plugin, PluginError, PluginEvent, PluginKind,
    PluginSpec, Processor, RenderedSection, VaultPath, Viewport,
    dom::{Document, NodeId},
};
use serde_json::{Map, Value};

use crate::{
    Error,
    report::{AsyncFailure, Stage},
    sample_vault,
};

/// How long a check waits for something that a plugin does in the background.
const PATIENCE: Duration = Duration::from_secs(10);
const POLL: Duration = Duration::from_millis(20);

/// What a plugin finds when it starts, beyond the sample vault.
#[derive(Clone, Copy, Default)]
pub struct Setup {
    /// The plugin's saved settings.
    pub data: Option<&'static str>,
    pub files: &'static [(&'static str, &'static str)],
    pub open: Option<&'static str>,
}

#[derive(Default)]
pub struct Observed {
    pub missing: Vec<String>,
    pub failures: Vec<AsyncFailure>,
    pub logged_errors: Vec<String>,
    pub commands: Vec<Command>,
    pub views: Vec<String>,
    pub leaves: Vec<Leaf>,
    pub processors: Vec<Processor>,
    pub notices: Vec<String>,
    /// Sections that changed after they were rendered.
    pub changed_sections: Vec<u32>,
}

pub struct Session {
    pub host: Arc<MemoryHost>,
    pub plugin: Arc<Plugin>,
    pub observed: Observed,
    open: VaultPath,
}

impl Session {
    pub fn start(folder: &Path, form_factor: FormFactor, setup: Setup) -> Result<Self, Error> {
        let manifest_text = fs::read_to_string(folder.join("manifest.json"))?;
        let manifest: Manifest = serde_json::from_str(&manifest_text)?;
        let open = VaultPath::parse(setup.open.unwrap_or(sample_vault::FIRST_NOTE))?;
        let host = Arc::new(sample_vault::create(
            &manifest.id,
            &manifest_text,
            setup.data,
            setup.files,
            &open,
        )?);
        let spec = PluginSpec {
            kind: PluginKind::Obsidian,
            manifest,
            source: fs::read_to_string(folder.join("main.js"))?,
            styles: fs::read_to_string(folder.join("styles.css")).ok(),
            granted: Permissions::all(),
            limits: Limits::default(),
            platform: platform(form_factor),
        };
        let plugin = Arc::new(Plugin::spawn(spec, host.clone())?);
        host.attach(Arc::downgrade(&plugin));
        Ok(Self {
            host,
            plugin,
            observed: Observed::default(),
            open,
        })
    }

    /// Loads and enables the plugin as the application does when it starts.
    pub fn enable(&mut self) -> Result<(), PluginError> {
        self.plugin.load().wait_blocking()?;
        self.plugin.enable().wait_blocking()?;
        self.tell_what_is_open();
        Ok(())
    }

    /// What the application says to a plugin that has just started.
    pub fn tell_what_is_open(&self) {
        let path = Some(self.open.clone());
        self.plugin.send(HostEvent::ActiveFileChanged { path });
        self.plugin
            .send(HostEvent::LayoutReady { is_opening: true });
    }

    pub fn collect(&mut self, during: Stage) {
        let observed = &mut self.observed;
        for event in self.host.take_events() {
            match event {
                PluginEvent::MissingApi { name } => observed.missing.push(name),
                PluginEvent::Failed(failure) => {
                    observed.failures.push(AsyncFailure::new(during, &failure));
                }
                PluginEvent::Console {
                    level: ConsoleLevel::Error,
                    text,
                } => observed
                    .logged_errors
                    .push(text.chars().take(600).collect()),
                PluginEvent::CommandAdded(command) => observed.commands.push(command),
                PluginEvent::CommandRemoved { id } => {
                    observed.commands.retain(|command| command.id != id);
                }
                PluginEvent::ViewAdded { view_type } => observed.views.push(view_type),
                PluginEvent::ViewRemoved { view_type } => {
                    observed.views.retain(|view| *view != view_type);
                }
                PluginEvent::ProcessorAdded(processor) => observed.processors.push(processor),
                PluginEvent::ProcessorRemoved { id } => {
                    observed.processors.retain(|processor| processor.id != id);
                }
                PluginEvent::LeafOpened(leaf) => {
                    observed.leaves.retain(|other| other.id != leaf.id);
                    observed.leaves.push(leaf);
                }
                PluginEvent::LeafClosed { id } => observed.leaves.retain(|leaf| leaf.id != id),
                PluginEvent::SectionChanged { id } => observed.changed_sections.push(id),
                PluginEvent::NoticeShown { text, .. } => observed.notices.push(text),
                _ => {}
            }
        }
    }

    pub fn settle(&mut self, during: Stage, time: Duration) {
        thread::sleep(time);
        self.collect(during);
    }

    pub fn read<T>(&self, read: impl FnOnce(&Document) -> T) -> T {
        let document = self.plugin.document();
        read(
            &document
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        )
    }

    /// Waits until `probe` finds something, and says what was missing when it never does.
    pub fn wait_for<T>(
        &mut self,
        what: &str,
        mut probe: impl FnMut(&Self) -> Option<T>,
    ) -> Result<T, String> {
        let deadline = Instant::now() + PATIENCE;
        loop {
            self.collect(Stage::Check);
            if let Some(found) = probe(self) {
                return Ok(found);
            }
            if let Some(reason) = self.plugin.stop_reason() {
                return Err(format!("the plugin stopped: {reason}"));
            }
            if Instant::now() > deadline {
                return Err(format!("{what} never came"));
            }
            thread::sleep(POLL);
        }
    }

    /// Runs a command as a user would, who waits until the application offers it.
    pub fn run_command(&mut self, id: &str) -> Result<(), String> {
        self.wait_for(&format!("the command {id}"), |session| {
            let mut commands = session.observed.commands.iter();
            commands.any(|command| command.id == id).then_some(())
        })?;
        match self.plugin.run_command(id).wait_blocking() {
            Ok(true) => Ok(()),
            Ok(false) => Err(format!("the command {id} does not apply")),
            Err(error) => Err(format!("the command {id} failed: {error}")),
        }
    }

    pub fn open_view(&mut self, view_type: &str) -> Result<Leaf, String> {
        let id = self
            .plugin
            .open_view(view_type, &Map::<String, Value>::new())
            .wait_blocking()
            .map_err(|error| format!("the view {view_type} failed: {error}"))?;
        self.wait_for("the view", |session| {
            let mut leaves = session.observed.leaves.iter();
            leaves.find(|leaf| leaf.id == id).cloned()
        })
    }

    /// Shows a note's sections as reading view does, in the plugin's document.
    pub fn render(&mut self, path: &VaultPath) -> Vec<Result<RenderedSection, String>> {
        let sections = self.host.show(path).into_iter();
        sections
            .map(|section| {
                let rendered = self.plugin.render_section(&section).wait_blocking();
                rendered.map_err(|error| error.to_string())
            })
            .collect()
    }

    pub fn open_settings(&mut self) -> Result<NodeId, String> {
        match self.plugin.open_settings().wait_blocking() {
            Ok(Some(plugin_host::Settings::Tab { node })) => Ok(node),
            Ok(_) => Err("the plugin has no settings tab".to_owned()),
            Err(error) => Err(format!("the settings failed: {error}")),
        }
    }

    pub fn click(&self, node: NodeId) {
        for kind in ["pointerdown", "mousedown", "pointerup", "mouseup", "click"] {
            self.plugin.send(HostEvent::Dom(DomEvent::new(kind, node)));
        }
    }

    pub fn text(&self, node: NodeId) -> String {
        self.read(|document| document.text_content(node))
    }
}

/// The elements below `node` that have a class, in document order.
pub fn with_class(document: &Document, node: NodeId, class: &str) -> Vec<NodeId> {
    document
        .descendants(node)
        .filter(|(id, _)| {
            document
                .element(*id)
                .is_some_and(|element| element.classes().any(|name| name == class))
        })
        .map(|(id, _)| id)
        .collect()
}

fn platform(form_factor: FormFactor) -> Platform {
    let desktop = form_factor == FormFactor::Desktop;
    let (os, width, height, pixel_ratio) = if desktop {
        (OperatingSystem::Macos, 1280.0, 800.0, 2.0)
    } else {
        (OperatingSystem::Ios, 390.0, 844.0, 3.0)
    };
    Platform {
        os,
        form_factor,
        language: "en".to_owned(),
        time_zone: "UTC".to_owned(),
        app_version: env!("CARGO_PKG_VERSION").to_owned(),
        obsidian_version: "1.13.0".to_owned(),
        vault_name: "Sample".to_owned(),
        vault_path: desktop.then(|| "/vaults/Sample".into()),
        dark_mode: false,
        viewport: Viewport {
            width,
            height,
            pixel_ratio,
        },
    }
}
