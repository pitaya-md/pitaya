use std::sync::Arc;

use language::{Language, Text, tr};

/// A page of the settings window, in the order that it lists them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Page {
    General,
    Vaults,
    Appearance,
    Editor,
    Hotkeys,
    Notifications,
    Templates,
    ImportExport,
    Plugins,
}

impl Page {
    pub const ALL: [Self; 9] = [
        Self::General,
        Self::Vaults,
        Self::Appearance,
        Self::Editor,
        Self::Hotkeys,
        Self::Notifications,
        Self::Templates,
        Self::ImportExport,
        Self::Plugins,
    ];

    /// The name in links.
    pub fn id(self) -> &'static str {
        match self {
            Self::General => "general",
            Self::Vaults => "vaults",
            Self::Appearance => "appearance",
            Self::Editor => "editor",
            Self::Notifications => "notifications",
            Self::Hotkeys => "hotkeys",
            Self::Templates => "templates",
            Self::ImportExport => "import-export",
            Self::Plugins => "plugins",
        }
    }

    pub fn label(self) -> Text {
        match self {
            Self::General => tr!("General"),
            Self::Vaults => tr!("Vaults"),
            Self::Appearance => tr!("Appearance"),
            Self::Editor => tr!("Editor"),
            Self::Notifications => tr!("Notifications"),
            Self::Hotkeys => tr!("Hotkeys"),
            Self::Templates => tr!("Templates"),
            Self::ImportExport => tr!("Import & Export"),
            Self::Plugins => tr!("Plugins"),
        }
    }

    pub fn description(self) -> Text {
        match self {
            Self::General => tr!("Language, startup, files and updates."),
            Self::Vaults => tr!("Vaults on this computer."),
            Self::Appearance => tr!("Theme, accent color, and interface typography."),
            Self::Editor => tr!("Editing behavior, indentation, and attachment storage."),
            Self::Notifications => tr!("Reminders of tasks, the daily digest and quiet hours."),
            Self::Hotkeys => tr!("Search, record, and reset command bindings for this vault."),
            Self::Templates => tr!("Starting points for new notes, and daily notes."),
            Self::ImportExport => tr!("Move notes between Pitaya and external document formats."),
            Self::Plugins => tr!("Plugins of this vault."),
        }
    }

    /// The fields of the page, in order.
    pub fn fields(self) -> impl Iterator<Item = Field> {
        let fields = Field::ALL.iter().copied();
        fields.filter(move |field| field.info().page == self)
    }
}

/// What the settings window says about a field, and where search finds it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FieldInfo {
    /// The name in links.
    pub id: &'static str,
    pub page: Page,
    pub section: Text,
    pub label: Text,
    /// `None` when the label says it all.
    pub description: Option<Text>,
    /// Other words that people search for.
    pub keywords: &'static [Text],
    /// The settings that it changes, as `section.key`.
    pub keys: &'static [&'static str],
}

/// Something on a page of the settings window that search finds. Pages that a plugin or another
/// feature adds have entries too.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub id: Arc<str>,
    pub section: Arc<str>,
    pub label: Arc<str>,
    pub description: Arc<str>,
    pub keywords: Vec<Arc<str>>,
}

impl Entry {
    /// Something that the app itself has, which search finds by its name and by the keywords.
    pub fn new(
        id: &str,
        section: Text,
        label: Text,
        description: Option<Text>,
        keywords: &[Text],
    ) -> Self {
        Self {
            id: id.into(),
            section: section.into(),
            label: label.into(),
            description: description.map(Arc::from).unwrap_or_default(),
            keywords: in_every_language([label].iter().chain(keywords)),
        }
    }
}

impl From<Field> for Entry {
    fn from(field: Field) -> Self {
        let info = field.info();
        Self::new(
            info.id,
            info.section,
            info.label,
            info.description,
            info.keywords,
        )
    }
}

/// Guides use the English names, so search finds both.
fn in_every_language<'a>(texts: impl Iterator<Item = &'a Text>) -> Vec<Arc<str>> {
    texts
        .flat_map(|text| {
            let words = Language::ALL.map(|language| text.in_language(language));
            words.into_iter().map(Arc::from)
        })
        .collect()
}

const LOCAL_VAULTS: Text = if cfg!(target_os = "macos") {
    tr!("On This Mac")
} else {
    tr!("On This Computer")
};
const LOCAL_VAULTS_LABEL: Text = if cfg!(target_os = "macos") {
    tr!("Vaults on this Mac")
} else {
    tr!("Vaults on this computer")
};

macro_rules! fields {
    ($($page:ident { $([$section:expr] { $($field:ident $id:literal {
        label: $label:expr,
        description: $description:expr,
        keywords: [$($keyword:expr),*],
        keys: [$($key:literal),*],
    })* })* })*) => {
        /// Something that a page of the settings window shows. Pages and search both come from this
        /// list.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum Field {
            $($($($field,)*)*)*
        }

        impl Field {
            pub const ALL: &'static [Self] = &[$($($(Self::$field,)*)*)*];

            pub fn info(self) -> &'static FieldInfo {
                match self {
                    $($($(Self::$field => const { &FieldInfo {
                        id: $id,
                        page: Page::$page,
                        section: $section,
                        label: $label,
                        description: $description,
                        keywords: &[$($keyword),*],
                        keys: &[$($key),*],
                    } },)*)*)*
                }
            }
        }
    };
}

fields! {
    General {
        [tr!("Language")] {
            Language "general.language" {
                label: tr!("Language of the app"),
                description: Some(tr!("System follows the language of this computer. Plugins \
                                       change when Pitaya opens again.")),
                keywords: [tr!("translation"), tr!("locale"), tr!("English"), tr!("Portuguese")],
                keys: ["general.language"],
            }
        }
        [tr!("At Launch")] {
            OpenLastVault "general.auto-open-vault" {
                label: tr!("Open last vault on startup"),
                description: None,
                keywords: [tr!("launch"), tr!("restore"), tr!("startup")],
                keys: ["general.autoOpenLastVault"],
            }
        }
        [tr!("Files")] {
            ExcludedFiles "general.excluded-files" {
                label: tr!("Excluded files"),
                description: Some(tr!("Folders and patterns such as drafts or *.tmp, separated \
                                       by commas. They stay out of the file list and the search.")),
                keywords: [tr!("ignore"), tr!("exclude"), tr!("patterns"), tr!("gitignore")],
                keys: ["files.excludePatterns"],
            }
            HiddenFiles "general.hidden-files" {
                label: tr!("Show hidden files"),
                description: Some(tr!("Files and folders whose name starts with a dot.")),
                keywords: [tr!("dotfiles"), tr!("invisible")],
                keys: ["files.hideHiddenFiles"],
            }
        }
        [tr!("Updates")] {
            CheckForUpdates "general.updates-auto-check" {
                label: tr!("Check for updates automatically"),
                description: Some(tr!("Downloads new versions in the background and installs \
                                       them when Pitaya quits.")),
                keywords: [tr!("auto update"), tr!("automatic"), tr!("background")],
                keys: ["updates.autoCheck"],
            }
            UpdateChannel "general.updates-channel" {
                label: tr!("Update channel"),
                description: Some(tr!("Beta gets prereleases before they reach stable.")),
                keywords: [tr!("beta"), tr!("prerelease"), tr!("stable"), tr!("channel")],
                keys: ["updates.channel"],
            }
        }
    }
    Vaults {
        [LOCAL_VAULTS] {
            LocalVaults "vaults.local" {
                label: LOCAL_VAULTS_LABEL,
                description: Some(tr!("Open, locate, stop syncing or remove vaults on this \
                                       device.")),
                keywords: [tr!("switch vault"), tr!("open vault"), tr!("recent vaults"), tr!("workspace"), tr!("add vault")],
                keys: [],
            }
        }
        [tr!("In Your Account")] {
            RemoteVaults "vaults.remote" {
                label: tr!("Vaults in your account"),
                description: Some(tr!("Download, leave or delete vaults that are only on the \
                                       server.")),
                keywords: [tr!("sync"), tr!("server"), tr!("cloud"), tr!("download"), tr!("leave vault"), tr!("delete vault"), tr!("invitation"), tr!("invite"), tr!("join")],
                keys: [],
            }
        }
    }
    Appearance {
        [tr!("Theme")] {
            ColorScheme "appearance.colorscheme" {
                label: tr!("Color scheme"),
                description: None,
                keywords: [tr!("dark mode"), tr!("light mode"), tr!("system"), tr!("colorscheme"), tr!("night")],
                keys: ["appearance.colorscheme"],
            }
            Theme "appearance.theme" {
                label: tr!("Theme"),
                description: None,
                keywords: [tr!("look"), tr!("style"), tr!("community theme")],
                keys: ["appearance.theme"],
            }
            AccentColor "appearance.accent-color" {
                label: tr!("Accent color"),
                description: None,
                keywords: [tr!("highlight"), tr!("tint"), tr!("colour")],
                keys: ["appearance.accentColor"],
            }
        }
        [tr!("Fonts")] {
            HeadingFont "appearance.heading-font" {
                label: tr!("Headings"),
                description: None,
                keywords: [tr!("heading font"), tr!("typeface"), tr!("font family"), tr!("title")],
                keys: ["appearance.headingFontFamily"],
            }
            EditorFont "appearance.editor-font" {
                label: tr!("Text"),
                description: None,
                keywords: [tr!("editor font"), tr!("typeface"), tr!("font family"), tr!("monospace")],
                keys: ["appearance.editorFontFamily"],
            }
            EditorFontSize "appearance.editor-font-size" {
                label: tr!("Text size"),
                description: None,
                keywords: [tr!("editor font size"), tr!("text size"), tr!("zoom"), tr!("scale")],
                keys: ["appearance.editorFontSize"],
            }
            InterfaceFont "appearance.ui-font" {
                label: tr!("Interface"),
                description: None,
                keywords: [tr!("interface font"), tr!("typeface"), tr!("font family"), tr!("ui font")],
                keys: ["appearance.uiFontFamily"],
            }
            InterfaceFontSize "appearance.ui-font-size" {
                label: tr!("Interface size"),
                description: None,
                keywords: [tr!("interface font size"), tr!("text size"), tr!("zoom"), tr!("scale")],
                keys: ["appearance.uiFontSize"],
            }
        }
        [tr!("Window")] {
            SidebarViewMenu "appearance.sidebar-view-menu" {
                label: tr!("Sidebar view menu"),
                description: Some(tr!("Choose Files, Search, Tasks and Tags from one menu \
                                       instead of a button for each.")),
                keywords: [tr!("ribbon"), tr!("sidebar icons"), tr!("sidebar buttons"), tr!("view switcher")],
                keys: ["appearance.sidebarViewMenu"],
            }
            NativeWindowEffects "appearance.native-window-effects" {
                label: tr!("Native window effects"),
                description: Some(tr!("Use macOS Sidebar material and Windows Mica.")),
                keywords: [tr!("vibrancy"), tr!("mica"), tr!("transparency"), tr!("blur"), tr!("translucent")],
                keys: ["appearance.nativeWindowEffects"],
            }
            WorkspaceMode "appearance.workspace-mode" {
                label: tr!("Workspace mode"),
                description: Some(tr!("Full shows sidebars, tabs and note details. Writing keeps \
                                       only the note and moves the rest one shortcut away.")),
                keywords: [tr!("writing mode"), tr!("focus"), tr!("zen"), tr!("distraction free"), tr!("minimal"), tr!("full workspace")],
                keys: ["appearance.workspaceMode"],
            }
        }
    }
    Editor {
        [tr!("Writing")] {
            SlashCommands "editor.slash-commands" {
                label: tr!("Slash commands"),
                description: Some(tr!("Show Markdown actions after typing / in the editor.")),
                keywords: [tr!("insert menu"), tr!("commands")],
                keys: ["editor.slashCommands"],
            }
            FormattingToolbar "editor.markdown-toolbar" {
                label: tr!("Formatting toolbar"),
                description: Some(tr!("Show formatting controls above selected text.")),
                keywords: [tr!("selection toolbar"), tr!("bold"), tr!("italic"), tr!("floating toolbar")],
                keys: ["editor.markdownToolbar"],
            }
            Folding "editor.folding" {
                label: tr!("Fold sections"),
                description: Some(tr!("Show folding controls for headings, lists, quotes, and \
                                       code blocks.")),
                keywords: [tr!("collapse"), tr!("folding")],
                keys: ["editor.folding"],
            }
        }
        [tr!("Reading")] {
            TextWidth "editor.text-width" {
                label: tr!("Text width"),
                description: None,
                keywords: [tr!("line length"), tr!("column"), tr!("readable"), tr!("full width"), tr!("margins")],
                keys: ["editor.textWidth"],
            }
            WordWrap "editor.word-wrap" {
                label: tr!("Word wrap"),
                description: None,
                keywords: [tr!("line wrap"), tr!("soft wrap")],
                keys: ["editor.wordWrap"],
            }
            LineNumbers "editor.line-numbers" {
                label: tr!("Show line numbers"),
                description: None,
                keywords: [tr!("gutter")],
                keys: ["editor.showLineNumbers"],
            }
            VimMode "editor.vim-mode" {
                label: tr!("Vim mode"),
                description: Some(tr!("Use Vim motions, modes, and command-line actions in the \
                                       editor.")),
                keywords: [tr!("vi"), tr!("modal editing"), tr!("keybindings")],
                keys: ["editor.vimMode"],
            }
        }
        [tr!("Images and Attachments")] {
            ImageStorage "editor.image-storage" {
                label: tr!("Where to keep images"),
                description: None,
                keywords: [tr!("attachments"), tr!("paste images"), tr!("dropped images"), tr!("assets")],
                keys: ["editor.imageStorageLocation"],
            }
            ImageFolder "editor.image-folder" {
                label: tr!("Custom image folder"),
                description: Some(tr!("Images will be saved relative to the active vault.")),
                keywords: [tr!("attachments folder"), tr!("assets folder")],
                keys: ["editor.imageStorageCustomPath"],
            }
        }
        [tr!("Indentation")] {
            TabSize "editor.tab-size" {
                label: tr!("Tab size"),
                description: None,
                keywords: [tr!("indent width"), tr!("indentation")],
                keys: ["editor.tabSize"],
            }
            UseSpaces "editor.use-spaces" {
                label: tr!("Use spaces instead of tabs"),
                description: None,
                keywords: [tr!("soft tabs"), tr!("indentation")],
                keys: ["editor.useSpaces"],
            }
        }
    }
    Notifications {
        [tr!("This Computer")] {
            NotificationPermission "notifications.permission" {
                label: tr!("System permission"),
                description: Some(tr!("Allow Pitaya to show notifications on this device.")),
                keywords: [tr!("allow"), tr!("system settings"), tr!("alerts"), tr!("permission")],
                keys: [],
            }
        }
        [tr!("Tasks")] {
            TaskReminders "notifications.task-reminders" {
                label: tr!("Task reminders"),
                description: Some(tr!("For tasks with a date and a reminder.")),
                keywords: [tr!("todo"), tr!("tasks"), tr!("alarm"), tr!("remind")],
                keys: ["tasks.remindersEnabled"],
            }
            DefaultReminder "notifications.default-reminder" {
                label: tr!("Default reminder"),
                description: Some(tr!("Used when a task has a time.")),
                keywords: [tr!("before"), tr!("minutes"), tr!("remind")],
                keys: ["tasks.defaultReminder"],
            }
            UntimedReminder "notifications.untimed-reminder" {
                label: tr!("Tasks without a time"),
                description: Some(tr!("Remind on the due day at this time.")),
                keywords: [tr!("morning"), tr!("all day"), tr!("remind")],
                keys: ["tasks.untimedReminderTime"],
            }
        }
        [tr!("Daily Digest")] {
            DailyDigest "notifications.digest" {
                label: tr!("Daily digest"),
                description: Some(tr!("One summary of today and overdue tasks.")),
                keywords: [tr!("summary"), tr!("morning"), tr!("today"), tr!("agenda")],
                keys: ["tasks.digestEnabled", "tasks.digestTime"],
            }
        }
        [tr!("Delivery")] {
            Mentions "notifications.mentions" {
                label: tr!("Mentions and comments"),
                description: Some(tr!("When someone @mentions you or replies in a thread.")),
                keywords: [tr!("mention"), tr!("comment"), tr!("reply"), tr!("thread")],
                keys: ["tasks.mentionsEnabled"],
            }
            QuietHours "notifications.quiet-hours" {
                label: tr!("Quiet hours"),
                description: Some(tr!("Reminders wait until quiet hours end.")),
                keywords: [tr!("do not disturb"), tr!("night"), tr!("sleep"), tr!("focus")],
                keys: ["tasks.quietHoursEnabled", "tasks.quietHoursStart", "tasks.quietHoursEnd"],
            }
            NotificationSound "notifications.sound" {
                label: tr!("Play a sound"),
                description: None,
                keywords: [tr!("audio"), tr!("silent"), tr!("mute")],
                keys: ["tasks.sound"],
            }
        }
    }
    Templates {
        [tr!("Defaults")] {
            DailyNotesTemplate "templates.daily-template" {
                label: tr!("Template of daily notes"),
                description: Some(tr!("Template used for new daily notes.")),
                keywords: [tr!("daily note"), tr!("template")],
                keys: ["dailyNotes.templateId"],
            }
            TeamTemplates "templates.show-team" {
                label: tr!("Show team templates"),
                description: Some(tr!("Templates shared with your groups appear in the pickers.")),
                keywords: [tr!("team"), tr!("shared"), tr!("group")],
                keys: ["templates.showTeam"],
            }
        }
    }
    ImportExport {
        [tr!("Import")] {
            ImportApps "import-export.apps" {
                label: tr!("Another app"),
                description: Some(tr!("Bring notes, attachments and links from Obsidian, Notion, \
                                       Evernote and other apps, in the background.")),
                keywords: [tr!("obsidian"), tr!("notion"), tr!("evernote"), tr!("enex"), tr!("logseq"), tr!("bear"), tr!("apple notes"), tr!("markdown"), tr!("migrate"), tr!("workspace"), tr!("zip"), tr!("html")],
                keys: [],
            }
            ImportFiles "import-export.batch-import" {
                label: tr!("Files"),
                description: Some(tr!("CSV, HTML, and PDF files are imported in parallel.")),
                keywords: [tr!("csv"), tr!("html"), tr!("pdf"), tr!("import files")],
                keys: [],
            }
        }
        [tr!("Export")] {
            ExportNote "import-export.export-note" {
                label: tr!("The open note"),
                description: None,
                keywords: [tr!("export"), tr!("html"), tr!("pdf"), tr!("csv"), tr!("print")],
                keys: [],
            }
        }
        [tr!("Daily Notes")] {
            DailyNotesFolder "templates.daily-folder" {
                label: tr!("Folder"),
                description: Some(tr!("Where new daily notes are created.")),
                keywords: [tr!("daily notes folder"), tr!("daily note"), tr!("journal"), tr!("today")],
                keys: ["dailyNotes.folder"],
            }
            DailyNotesFormat "templates.daily-format" {
                label: tr!("Date format"),
                description: Some(tr!("File name pattern, such as yyyy-MM-dd.")),
                keywords: [tr!("daily note"), tr!("date"), tr!("file name")],
                keys: ["dailyNotes.format"],
            }
        }
    }
    Plugins {
        [tr!("Plugins From Other People")] {
            AllowCommunityPlugins "plugins.allow-community" {
                label: tr!("Allow plugins from other people"),
                description: None,
                keywords: [tr!("third-party"), tr!("extensions"), tr!("allow"), tr!("safety")],
                keys: ["plugins.allowCommunity"],
            }
        }
        [tr!("Core Plugins")] {
            CorePlugins "plugins.core" {
                label: tr!("Core plugins"),
                description: Some(tr!("Built-in plugin modules shipped with Pitaya.")),
                keywords: [tr!("extensions"), tr!("built-in")],
                keys: [],
            }
        }
        [tr!("Installed Plugins")] {
            CommunityPlugins "plugins.community" {
                label: tr!("Installed plugins"),
                description: Some(tr!("The plugins in this vault.")),
                keywords: [tr!("extensions"), tr!("marketplace"), tr!("install")],
                keys: [],
            }
        }
    }
}
