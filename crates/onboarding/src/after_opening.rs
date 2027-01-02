use std::sync::Arc;

use gpui::{App, Context, Global, Window, WindowId};
use language::{Language, Text, tr};
use rustc_hash::FxHashMap;
use settings::{ColorScheme, VaultSettings};
use vault::{Vault, VaultPath};
use workspace::{Commands, Workspace};

const WELCOME_NAME: Text = tr!("Welcome to Pitaya.md");

fn welcome(language: Language) -> &'static str {
    match language {
        Language::English => include_str!("welcome.md"),
        Language::Portuguese => include_str!("welcome.pt-BR.md"),
    }
}

/// Whether a person has put nothing in this vault yet: it is empty, or it has only the welcome note as
/// it was made. Blocks.
pub fn is_untouched(vault: &Vault) -> bool {
    let files = vault.snapshot();
    let mut entries = files.entries();
    match (entries.next(), entries.next()) {
        (None, _) => true,
        (Some(only), None) => Language::ALL.into_iter().any(|language| {
            only.name() == WELCOME_NAME.in_language(language)
                && vault
                    .read(only.path())
                    .is_ok_and(|note| *note.text == *welcome(language))
        }),
        _ => false,
    }
}

pub(crate) const SYNC_SETTINGS: &str = "sync.settings";
pub(crate) const OBSIDIAN_SETTINGS: &str = "import.obsidian-settings";

/// What happens in a vault when it shows for the first time.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct AfterOpening {
    pub color_scheme: ColorScheme,
    /// Patterns of what the person does not want to see.
    pub excluded: Vec<Arc<str>>,
    pub adds_welcome_note: bool,
    pub uses_obsidian_settings: bool,
    pub opens_sync: bool,
}

/// By the window that a vault opens in, until the vault shows there.
#[derive(Default)]
struct Waiting(FxHashMap<WindowId, AfterOpening>);

impl Global for Waiting {}

impl AfterOpening {
    pub(crate) fn expect(self, window: WindowId, cx: &mut App) {
        cx.default_global::<Waiting>().0.insert(window, self);
    }

    /// The vault did not open in this window. The next one there has nothing to do with it.
    pub(crate) fn forget(window: WindowId, cx: &mut App) {
        cx.default_global::<Waiting>().0.remove(&window);
    }

    fn run(self, workspace: &Workspace, window: &mut Window, cx: &mut Context<Workspace>) {
        self.set_up(workspace, cx);
        if self.adds_welcome_note {
            add_welcome_note(workspace, window, cx);
        }
        // An action finds the workspace once it was drawn, which is after the callbacks of the first
        // frame.
        cx.on_next_frame(window, move |_, window, cx| {
            cx.on_next_frame(window, move |_, window, cx| self.lead_on(window, cx));
        });
    }

    fn set_up(&self, workspace: &Workspace, cx: &mut App) {
        if self.color_scheme == ColorScheme::default() && self.excluded.is_empty() {
            return;
        }
        let config = workspace.vault().read(cx).config().clone();
        let settings = config.read(cx).settings.clone();
        let (color_scheme, excluded) = (self.color_scheme, self.excluded.clone());
        settings.update(cx, |settings, cx| {
            let change = move |all: &mut VaultSettings| {
                if color_scheme != ColorScheme::default() {
                    all.appearance.color_scheme = color_scheme;
                }
                let patterns = &mut all.files.exclude_patterns;
                for pattern in &excluded {
                    if !patterns.contains(pattern) {
                        patterns.push(pattern.clone());
                    }
                }
            };
            settings.update(change, cx);
        });
    }

    fn lead_on(self, window: &mut Window, cx: &mut App) {
        let commands = [
            (self.uses_obsidian_settings, OBSIDIAN_SETTINGS),
            (self.opens_sync, SYNC_SETTINGS),
        ];
        for (is_wanted, id) in commands {
            if let Some(command) = Commands::get(id, cx).filter(|_| is_wanted) {
                window.dispatch_action(command.action().boxed_clone(), cx);
            }
        }
    }
}

fn add_welcome_note(workspace: &Workspace, window: &Window, cx: &mut Context<Workspace>) {
    let path = match VaultPath::parse(WELCOME_NAME.as_str()) {
        Ok(path) => path,
        Err(error) => return log::error!("the name of the welcome note is wrong: {error}"),
    };
    let vault = workspace.vault().clone();
    let created = vault.update(cx, |vault, cx| {
        vault.create_file(path, welcome(language::current()).into(), cx)
    });
    cx.spawn_in(window, async move |this, cx| {
        let created = created.await;
        this.update_in(cx, |this, window, cx| match created {
            Ok(note) => this.open_path(note, None, window, cx),
            Err(error) => this.report(tr!("The Welcome Note Was Not Made").as_str(), &error, cx),
        })
        .ok();
    })
    .detach();
}

pub(crate) fn init(cx: &mut App) {
    cx.observe_new::<Workspace>(|_, window, cx| {
        let Some(window) = window else {
            return;
        };
        let id = window.window_handle().window_id();
        if let Some(after) = cx.default_global::<Waiting>().0.remove(&id) {
            cx.defer_in(window, move |this, window, cx| after.run(this, window, cx));
        }
    })
    .detach();
}
