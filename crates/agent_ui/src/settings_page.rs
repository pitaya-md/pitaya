use agent_setup::{AGENTS, Agent};
use gpui::{
    App, AppContext, Context, Div, Entity, InteractiveElement, IntoElement, ParentElement, Render,
    SharedString, Styled, Subscription, WeakEntity, Window, div,
};
use language::{Text, tr};
use memory::{AgentId, Grant, Mode, Reach};
use settings::Entry;
use settings_ui::{
    SettingsPage, SettingsPages, SettingsRow, SettingsSection, VaultConfig, open_asking_dialog,
    open_dialog, open_settings, run_command,
};
use sync_client::AgentAccess;
use sync_ui::{VaultSync, dialog::press};
use ui::{
    Button, ButtonVariant, ControlSize, IconName, Label, Switch, TextField, TextFieldEvent, Tone,
    rems_from_px,
};
use vault::VaultPath;

use crate::{
    AgentMemory,
    add_dialog::{AddDialog, Added},
    agent_dialog::{AgentDialog, names},
    changes_dialog::ChangesDialog,
    cloud::{self, Known, Remote},
    cloud_dialog::{AccessesChanged, ChangesAsked, CloudDialog},
    connection::AgentProgram,
    memory_page,
    pip_dialog::PipDialog,
    turn_off_dialog::turn_off,
};

pub(crate) const PAGE: &str = "agents";
const PIP: &str = "pip";
const SYNC_PAGE: &str = "sync";
const SWITCH: Text = tr!("Use AI in This Vault");
const FIELD_WIDTH: f32 = 200.;

/// What agents may do in the active vault, and how one connects.
struct AgentsPage {
    memory: Option<WeakEntity<AgentMemory>>,
    folder: Entity<TextField>,
    /// The folder of memories when it was last shown in its field.
    shown_folder: SharedString,
    folder_problem: Option<SharedString>,
    /// The ids of the agents that are on this computer.
    present: Vec<&'static str>,
    remote: Option<Remote>,
    cloud: Option<Known>,
    /// Why no agent in the cloud can be added.
    cloud_problem: Option<String>,
    /// Why the accesses that there are cannot be shown.
    cloud_failure: Option<String>,
    waits: Vec<Subscription>,
    _subscriptions: Vec<Subscription>,
}

pub(crate) fn register(cx: &mut App) {
    let entry = |id: &str, section: &str, label: &str, keywords: &[&str]| Entry {
        id: id.into(),
        section: section.into(),
        label: label.into(),
        description: "".into(),
        keywords: keywords.iter().copied().map(Into::into).collect(),
    };
    let page =
        SettingsPage::for_vault(PAGE, tr!("AI"), IconName::Sparkles, |config, window, cx| {
            let config = config.clone();
            cx.new(|cx| AgentsPage::new(&config, window, cx))
        })
        .entries(move |_| {
            vec![entry(
                "agents.on",
                tr!("AI").as_str(),
                SWITCH.as_str(),
                &["memory", "agents", "MCP", "assistant", "Claude", "Codex"],
            )]
        });
    SettingsPages::register([page], cx);
}

pub(crate) fn selected(id: &'static str, child: impl IntoElement) -> Div {
    div().debug_selector(|| id.to_owned()).child(child)
}

fn folder(text: &str) -> Result<VaultPath, SharedString> {
    let folder = VaultPath::parse(text.trim().trim_matches('/'));
    let folder =
        folder.map_err(|_| SharedString::from(tr!("This is not the name of a folder.")))?;
    match folder.is_root() || folder.is_config() {
        true => Err(tr!("Choose a folder in the vault, not all of it.").into()),
        false => Ok(folder),
    }
}

/// What a person calls an agent that Pitaya can set up.
pub(crate) fn label(agent: &Agent) -> &'static str {
    match agent.id {
        "vs-code" => tr!("VS Code with Copilot").as_str(),
        "other" => tr!("Another Agent").as_str(),
        _ => agent.name,
    }
}

pub(crate) fn icon(agent: &Agent) -> IconName {
    match agent.id {
        "claude-code" => IconName::CodeBlock,
        "codex" => IconName::Code,
        "cursor" => IconName::Cursor,
        "vs-code" => IconName::Window,
        "claude-desktop" => IconName::Monitor,
        _ => IconName::Puzzle,
    }
}

/// What a connected agent may do, in a few words.
fn state(grant: &Grant) -> String {
    let reach = grant.reach();
    if reach.is_empty() {
        return tr!("Only the memories").to_string();
    }
    match (grant.mode, reach) {
        (Mode::Read, Reach::All) => tr!("Reads all folders").to_string(),
        (Mode::Suggest, Reach::All) => tr!("Reads and suggests in all folders").to_string(),
        (mode, Reach::These(folders)) => {
            let folders = names(&folders);
            match mode {
                Mode::Read => tr!("Reads {folders}"),
                Mode::Suggest => tr!("Reads and suggests in {folders}"),
            }
        }
    }
}

impl AgentsPage {
    fn new(config: &Entity<VaultConfig>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let memory = AgentMemory::of_config(config, cx);
        let folder = cx.new(|cx| TextField::new(tr!("Folder for memories"), window, cx));
        let mut subscriptions = vec![cx.subscribe(&folder, |this, _, event, cx| match event {
            TextFieldEvent::Submitted | TextFieldEvent::Blurred => this.move_memories(cx),
            TextFieldEvent::Cancelled => this.show_folder(cx),
            TextFieldEvent::Changed => {}
        })];
        subscriptions.extend(memory.as_ref().map(|memory| {
            cx.observe(memory, |this, memory, cx| {
                let folder = memory.read(cx).settings().memory_folder();
                if *folder.as_str() != *this.shown_folder {
                    this.show_folder(cx);
                }
                cx.notify();
            })
        }));
        let mut this = Self {
            memory: memory.map(|memory| memory.downgrade()),
            folder,
            shown_folder: SharedString::default(),
            folder_problem: None,
            present: Vec::new(),
            remote: None,
            cloud: None,
            cloud_problem: None,
            cloud_failure: None,
            waits: Vec::new(),
            _subscriptions: subscriptions,
        };
        this.show_folder(cx);
        Self::look_for_agents(cx);
        this.load_cloud(cx);
        this
    }

    fn load_cloud(&mut self, cx: &mut Context<Self>) {
        let Some(memory) = self.memory() else {
            return;
        };
        let vault = memory.read(cx).vault().clone();
        let remote = match Remote::of(&vault, cx) {
            Ok(remote) => remote,
            Err(problem) => {
                self.cloud_problem = Some(problem);
                return;
            }
        };
        self.remote = Some(remote.clone());
        let known = cx.background_spawn(async move { remote.known() });
        cx.spawn(async move |this, cx| {
            let known = known.await;
            this.update(cx, |this, cx| {
                match known {
                    Ok(known) => {
                        let has_agents = known.is_some();
                        this.cloud = known;
                        this.cloud_problem = (!has_agents).then(|| {
                            tr!("This server does not offer access for agents").to_string()
                        });
                        this.cloud_failure = None;
                    }
                    Err(problem) => {
                        this.cloud_problem = Some(problem.clone());
                        this.cloud_failure = Some(problem);
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn open_cloud(
        &mut self,
        access: Option<AgentAccess>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(remote), Some(memory)) = (self.remote.clone(), self.memory()) else {
            return;
        };
        let Some(known) = &self.cloud else {
            self.load_cloud(cx);
            return;
        };
        let memory = memory.read(cx);
        let Some(files) = memory.files(cx) else {
            return;
        };
        let memories = memory.settings().memory_folder().clone();
        let seen = access.clone();
        let dialog =
            cx.new(|cx| CloudDialog::new(remote, known, access, files, memories, window, cx));
        self.waits = vec![cx.subscribe(&dialog, |this, _, _: &AccessesChanged, cx| {
            this.load_cloud(cx)
        })];
        self.waits.extend(seen.map(|access| {
            cx.subscribe_in(
                &dialog,
                window,
                move |_, _, _: &ChangesAsked, window, cx| {
                    let access = access.clone();
                    // The dialog that asked is still closing.
                    cx.defer_in(window, move |this, window, cx| {
                        this.open_changes(access, window, cx);
                    });
                },
            )
        }));
        let asked = dialog.downgrade();
        let may_leave = move |_: &mut Window, cx: &mut App| {
            let may_leave = asked.update(cx, |dialog, cx| dialog.may_leave(cx));
            may_leave.unwrap_or(true)
        };
        open_asking_dialog(tr!("Cloud Agent"), dialog, may_leave, window, cx);
    }

    fn open_changes(&mut self, access: AgentAccess, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(remote), Some(memory)) = (self.remote.clone(), self.memory()) else {
            return;
        };
        let creator = self
            .cloud
            .as_ref()
            .and_then(|known| known.other_creator(&access));
        let open = memory.read(cx).open_vault();
        let sync = open.map(|open| VaultSync::of(&open, cx));
        let dialog = cx.new(|cx| ChangesDialog::new(remote, access, creator, sync, cx));
        self.waits = vec![cx.subscribe(&dialog, |this, _, _: &AccessesChanged, cx| {
            this.load_cloud(cx);
        })];
        open_dialog(tr!("Changes"), dialog, window, cx);
    }

    fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(memory) = self.memory() else {
            return;
        };
        let connected = memory.read(cx).settings().agents();
        let connected = AGENTS
            .iter()
            .map(|agent| agent.id)
            .filter(|id| AgentId::parse(id).is_ok_and(|id| connected.contains_key(&id)));
        let (present, connected) = (self.present.clone(), connected.collect());
        let problem = self.cloud_problem.clone();
        let dialog = cx.new(|cx| AddDialog::new(present, connected, problem, cx));
        self.waits = vec![
            cx.subscribe_in(&dialog, window, |_, _, added: &Added, window, cx| {
                let id = match added {
                    Added::Cloud => None,
                    Added::Here(id) => Some(*id),
                };
                // The dialog that asked is still closing.
                cx.defer_in(window, move |this, window, cx| match id {
                    None if this.remote.is_none() => open_settings(Some(SYNC_PAGE), cx),
                    None => this.open_cloud(None, window, cx),
                    Some(id) => this.open_agent(id, window, cx),
                });
            }),
        ];
        open_dialog(tr!("Add Agent"), dialog, window, cx);
    }

    fn open_agent(&self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let agent = AGENTS.iter().find(|agent| agent.id == id);
        let (Some(agent), Ok(id), Some(memory)) = (agent, AgentId::parse(id), self.memory()) else {
            return;
        };
        let Some(files) = memory.read(cx).files(cx) else {
            return;
        };
        let dialog = cx.new(|cx| AgentDialog::new(agent, id, &memory, files, window, cx));
        open_dialog(label(agent), dialog, window, cx);
    }

    fn open_pip(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Ok(id), Some(memory)) = (AgentId::parse(PIP), self.memory()) else {
            return;
        };
        let Some(files) = memory.read(cx).files(cx) else {
            return;
        };
        let dialog = cx.new(|cx| PipDialog::new(id, &memory, files, window, cx));
        open_dialog("Pip", dialog, window, cx);
    }

    fn look_for_agents(cx: &mut Context<Self>) {
        let Some(program) = cx.try_global::<AgentProgram>() else {
            return;
        };
        let places = program.places().clone();
        let present = cx.background_spawn(async move {
            let present = AGENTS.iter().filter(|agent| agent.is_here(&places));
            present.map(|agent| agent.id).collect()
        });
        cx.spawn(async move |this, cx| {
            let present = present.await;
            this.update(cx, |this, cx| {
                this.present = present;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn memory(&self) -> Option<Entity<AgentMemory>> {
        self.memory.as_ref()?.upgrade()
    }

    fn show_folder(&mut self, cx: &mut Context<Self>) {
        let Some(memory) = self.memory() else {
            return;
        };
        let folder = memory.read(cx).settings().memory_folder().to_string();
        self.folder
            .update(cx, |field, cx| field.set_text(&folder, cx));
        self.shown_folder = folder.into();
        self.folder_problem = None;
        cx.notify();
    }

    fn move_memories(&mut self, cx: &mut Context<Self>) {
        let text = self.folder.read(cx).text(cx);
        let Some(memory) = self.memory().filter(|_| *text != *self.shown_folder) else {
            return;
        };
        match folder(&text) {
            Ok(folder) => {
                self.folder_problem = None;
                memory.update(cx, |memory, cx| memory.set_memory_folder(folder, cx));
            }
            Err(problem) => self.folder_problem = Some(problem),
        }
        cx.notify();
    }

    fn switch(&self, memory: &Entity<AgentMemory>, cx: &App) -> SettingsSection {
        let state = memory.read(cx);
        let has_cloud = self
            .cloud
            .as_ref()
            .is_some_and(|known| !known.accesses.is_empty());
        let change = memory.downgrade();
        let switch = Switch::new("agents.on-switch", SWITCH, state.is_on())
            .hide_label()
            .on_toggle(move |is_on, window, cx| {
                let Some(memory) = change.upgrade() else {
                    return;
                };
                match is_on {
                    true => memory.update(cx, |memory, cx| memory.set_on(true, cx)),
                    false => turn_off(&memory, window, cx),
                }
            });
        let section = SettingsSection::untitled().child(
            SettingsRow::new("agents.on", SWITCH)
                .description(match has_cloud {
                    true => {
                        tr!(
                            "Only on this computer. Cloud agents keep their access until you end it"
                        )
                    }
                    false => tr!("Only on this computer"),
                })
                .problem(state.problem().or(state.left()).cloned())
                .child(selected("agents.on-switch", switch)),
        );
        match state.is_on() {
            true => match state.lost() {
                Some(lost) => section.footer(lost),
                None => section,
            },
            false => section.footer(tr!(
                "Connect the agents that you already use, such as Claude Code and Codex. They \
                 share one memory, and you review what each one changes. Pitaya has no model of \
                 its own and charges nothing for this."
            )),
        }
    }

    fn agents(&self, memory: &Entity<AgentMemory>, cx: &Context<Self>) -> SettingsSection {
        let grants = memory.read(cx).settings().agents();
        let add = press(cx, Self::add);
        let add = Button::new("agents.add", tr!("Add Agent…"))
            .variant(ButtonVariant::Secondary)
            .size(ControlSize::Small)
            .on_click(move |_, window, cx| add(window, cx));
        let here = AGENTS.iter().filter_map(|agent| {
            let grant = grants.get(&AgentId::parse(agent.id).ok()?)?;
            let open = press(cx, move |this: &mut Self, window, cx| {
                this.open_agent(agent.id, window, cx);
            });
            Some(
                SettingsRow::new(format!("agents.{}", agent.id), label(agent))
                    .icon(icon(agent))
                    .description(state(grant))
                    .on_open(open),
            )
        });
        let here: Vec<_> = here.collect();
        let cloud = self.cloud_agents(memory, cx);
        let pip = grants.iter().find(|(id, _)| id.as_str() == PIP);
        let pip = SettingsRow::new("agents.pip", "Pip")
            .icon(IconName::Pip)
            .description(pip.map_or_else(|| tr!("Off").to_string(), |(_, grant)| state(grant)))
            .on_open(press(cx, Self::open_pip));
        SettingsSection::new(tr!("Agents"))
            .action(div().debug_selector(|| "agents.add".to_owned()).child(add))
            .child(pip)
            .children(here)
            .children(cloud)
            .footer(tr!(
                "What an agent reads goes to the company that runs its model. A program that can \
                 open the files of your vault is not held back by this."
            ))
    }

    fn cloud_agents(&self, memory: &Entity<AgentMemory>, cx: &Context<Self>) -> Vec<SettingsRow> {
        let files = memory.read(cx).files(cx);
        let failure = self.cloud_failure.clone().map(|problem| {
            SettingsRow::new("agents.cloud-failure", tr!("Cloud Agents"))
                .icon(IconName::Cloud)
                .problem(Some(problem))
        });
        let Some(known) = &self.cloud else {
            return failure.into_iter().collect();
        };
        let rows = known.accesses.iter().map(|access| {
            let opened = access.clone();
            let open = press(cx, move |this: &mut Self, window, cx| {
                this.open_cloud(Some(opened.clone()), window, cx);
            });
            let state = cloud::state(access);
            let state = match known.other_creator(access) {
                Some(creator) => tr!("{state} · Made by {creator}"),
                None => state,
            };
            let missing = files
                .as_ref()
                .and_then(|files| cloud::missing(access, files));
            SettingsRow::new(
                format!("agents.cloud-{}", access.id),
                access.grant.name.clone(),
            )
            .icon(IconName::Cloud)
            .description(state)
            .problem(missing)
            .on_open(open)
        });
        failure.into_iter().chain(rows).collect()
    }

    fn memories(&self, memory: &Entity<AgentMemory>, cx: &App) -> SettingsSection {
        let waiting = match memory.read(cx).inbox().count() {
            0 => None,
            1 => Some(tr!("1 waits for you").to_string()),
            count => Some(tr!("{count} wait for you")),
        };
        SettingsSection::new(tr!("Memory"))
            .child(
                SettingsRow::new("agents.review", tr!("Memories and Suggestions"))
                    .icon(IconName::Bulb)
                    .description(tr!(
                        "What agents remember and suggest, and what they changed"
                    ))
                    .children(waiting.map(|waiting| Label::new(waiting).tone(Tone::Secondary)))
                    .on_open(|_, cx| run_command(memory_page::COMMAND, cx)),
            )
            .child(
                SettingsRow::new("agents.folder", tr!("Folder"))
                    .icon(IconName::Folder)
                    .description(tr!("Every connected agent reads and writes here"))
                    .problem(self.folder_problem.clone())
                    .child(
                        div()
                            .w(rems_from_px(FIELD_WIDTH))
                            .child(self.folder.clone()),
                    ),
            )
            .footer(tr!(
                "Another folder does not move the notes that are there."
            ))
    }
}

impl Render for AgentsPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page = div().flex().flex_col().gap(rems_from_px(24.));
        let Some(memory) = self.memory() else {
            return page;
        };
        let page = page.child(self.switch(&memory, cx));
        if !memory.read(cx).is_on() {
            // The switch does not reach them, so the person can still see and end them.
            let cloud = self.cloud_agents(&memory, cx);
            return page.children((!cloud.is_empty()).then(|| {
                SettingsSection::new(tr!("Cloud Agents"))
                    .children(cloud)
                    .footer(tr!("These still have access. End each one to stop it."))
            }));
        }
        page.child(self.agents(&memory, cx))
            .child(self.memories(&memory, cx))
    }
}
