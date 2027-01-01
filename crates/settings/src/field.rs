use std::sync::Arc;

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

    /// The same in the TypeScript apps.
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

    pub fn label(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Vaults => "Vaults",
            Self::Appearance => "Appearance",
            Self::Editor => "Editor",
            Self::Notifications => "Notifications",
            Self::Hotkeys => "Hotkeys",
            Self::Templates => "Templates",
            Self::ImportExport => "Import & Export",
            Self::Plugins => "Plugins",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::General => "Startup, files and updates.",
            Self::Vaults => "Vaults on this computer.",
            Self::Appearance => "Theme, accent color, and interface typography.",
            Self::Editor => "Editing behavior, indentation, and attachment storage.",
            Self::Notifications => "Reminders of tasks, the daily digest and quiet hours.",
            Self::Hotkeys => "Search, record, and reset command bindings for this vault.",
            Self::Templates => "Starting points for new notes, and daily notes.",
            Self::ImportExport => "Move notes between Pitaya and external document formats.",
            Self::Plugins => "Plugins of this vault.",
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
    /// The same in the TypeScript apps, which link to fields by it.
    pub id: &'static str,
    pub page: Page,
    pub section: &'static str,
    pub label: &'static str,
    /// Empty when the label says it all.
    pub description: &'static str,
    /// Other words that people search for.
    pub keywords: &'static [&'static str],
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

impl From<Field> for Entry {
    fn from(field: Field) -> Self {
        let info = field.info();
        Self {
            id: info.id.into(),
            section: info.section.into(),
            label: info.label.into(),
            description: info.description.into(),
            keywords: info.keywords.iter().copied().map(Arc::from).collect(),
        }
    }
}

const LOCAL_VAULTS: &str = if cfg!(target_os = "macos") {
    "On This Mac"
} else {
    "On This Computer"
};
const LOCAL_VAULTS_LABEL: &str = if cfg!(target_os = "macos") {
    "Vaults on this Mac"
} else {
    "Vaults on this computer"
};

macro_rules! fields {
    ($($page:ident { $($section:tt { $($field:ident $id:literal {
        label: $label:expr,
        description: $description:literal,
        keywords: [$($keyword:literal),*],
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
                    $($($(Self::$field => &FieldInfo {
                        id: $id,
                        page: Page::$page,
                        section: $section,
                        label: $label,
                        description: $description,
                        keywords: &[$($keyword),*],
                        keys: &[$($key),*],
                    },)*)*)*
                }
            }
        }
    };
}

fields! {
    General {
        "At Launch" {
            OpenLastVault "general.auto-open-vault" {
                label: "Open last vault on startup",
                description: "",
                keywords: ["launch", "restore", "startup"],
                keys: ["general.autoOpenLastVault"],
            }
        }
        "Files" {
            ExcludedFiles "general.excluded-files" {
                label: "Excluded files",
                description: "Folders and patterns such as drafts or *.tmp, separated by commas. They stay out of the file list and the search.",
                keywords: ["ignore", "exclude", "patterns", "gitignore"],
                keys: ["files.excludePatterns"],
            }
            HiddenFiles "general.hidden-files" {
                label: "Show hidden files",
                description: "Files and folders whose name starts with a dot.",
                keywords: ["dotfiles", "invisible"],
                keys: ["files.hideHiddenFiles"],
            }
        }
        "Updates" {
            CheckForUpdates "general.updates-auto-check" {
                label: "Check for updates automatically",
                description: "Downloads new versions in the background and installs them when Pitaya quits.",
                keywords: ["auto update", "automatic", "background"],
                keys: ["updates.autoCheck"],
            }
            UpdateChannel "general.updates-channel" {
                label: "Update channel",
                description: "Beta gets prereleases before they reach stable.",
                keywords: ["beta", "prerelease", "stable", "channel"],
                keys: ["updates.channel"],
            }
        }
    }
    Vaults {
        LOCAL_VAULTS {
            LocalVaults "vaults.local" {
                label: LOCAL_VAULTS_LABEL,
                description: "Open, locate, stop syncing or remove vaults on this device.",
                keywords: ["switch vault", "open vault", "recent vaults", "workspace", "add vault"],
                keys: [],
            }
        }
        "In Your Account" {
            RemoteVaults "vaults.remote" {
                label: "Vaults in your account",
                description: "Download, leave or delete vaults that are only on the server.",
                keywords: ["sync", "server", "cloud", "download", "leave vault", "delete vault", "invitation", "invite", "join"],
                keys: [],
            }
        }
    }
    Appearance {
        "Theme" {
            ColorScheme "appearance.colorscheme" {
                label: "Color scheme",
                description: "",
                keywords: ["dark mode", "light mode", "system", "colorscheme", "night"],
                keys: ["appearance.colorscheme"],
            }
            Theme "appearance.theme" {
                label: "Theme",
                description: "",
                keywords: ["look", "style", "community theme"],
                keys: ["appearance.theme"],
            }
            AccentColor "appearance.accent-color" {
                label: "Accent color",
                description: "",
                keywords: ["highlight", "tint", "colour"],
                keys: ["appearance.accentColor"],
            }
        }
        "Fonts" {
            HeadingFont "appearance.heading-font" {
                label: "Headings",
                description: "",
                keywords: ["heading font", "typeface", "font family", "title"],
                keys: ["appearance.headingFontFamily"],
            }
            EditorFont "appearance.editor-font" {
                label: "Text",
                description: "",
                keywords: ["editor font", "typeface", "font family", "monospace"],
                keys: ["appearance.editorFontFamily"],
            }
            EditorFontSize "appearance.editor-font-size" {
                label: "Text size",
                description: "",
                keywords: ["editor font size", "text size", "zoom", "scale"],
                keys: ["appearance.editorFontSize"],
            }
            InterfaceFont "appearance.ui-font" {
                label: "Interface",
                description: "",
                keywords: ["interface font", "typeface", "font family", "ui font"],
                keys: ["appearance.uiFontFamily"],
            }
            InterfaceFontSize "appearance.ui-font-size" {
                label: "Interface size",
                description: "",
                keywords: ["interface font size", "text size", "zoom", "scale"],
                keys: ["appearance.uiFontSize"],
            }
        }
        "Window" {
            SidebarViewMenu "appearance.sidebar-view-menu" {
                label: "Sidebar view menu",
                description: "Choose Files, Search, Tasks and Tags from one menu instead of a button for each.",
                keywords: ["ribbon", "sidebar icons", "sidebar buttons", "view switcher"],
                keys: ["appearance.sidebarViewMenu"],
            }
            NativeWindowEffects "appearance.native-window-effects" {
                label: "Native window effects",
                description: "Use macOS Sidebar material and Windows Mica.",
                keywords: ["vibrancy", "mica", "transparency", "blur", "translucent"],
                keys: ["appearance.nativeWindowEffects"],
            }
            WorkspaceMode "appearance.workspace-mode" {
                label: "Workspace mode",
                description: "Full shows sidebars, tabs and note details. Writing keeps only the note and moves the rest one shortcut away.",
                keywords: ["writing mode", "focus", "zen", "distraction free", "minimal", "full workspace"],
                keys: ["appearance.workspaceMode"],
            }
        }
    }
    Editor {
        "Writing" {
            SlashCommands "editor.slash-commands" {
                label: "Slash commands",
                description: "Show Markdown actions after typing / in the editor.",
                keywords: ["insert menu", "commands"],
                keys: ["editor.slashCommands"],
            }
            FormattingToolbar "editor.markdown-toolbar" {
                label: "Formatting toolbar",
                description: "Show formatting controls above selected text.",
                keywords: ["selection toolbar", "bold", "italic", "floating toolbar"],
                keys: ["editor.markdownToolbar"],
            }
            Folding "editor.folding" {
                label: "Fold sections",
                description: "Show folding controls for headings, lists, quotes, and code blocks.",
                keywords: ["collapse", "folding"],
                keys: ["editor.folding"],
            }
        }
        "Reading" {
            TextWidth "editor.text-width" {
                label: "Text width",
                description: "",
                keywords: ["line length", "column", "readable", "full width", "margins"],
                keys: ["editor.textWidth"],
            }
            WordWrap "editor.word-wrap" {
                label: "Word wrap",
                description: "",
                keywords: ["line wrap", "soft wrap"],
                keys: ["editor.wordWrap"],
            }
            LineNumbers "editor.line-numbers" {
                label: "Show line numbers",
                description: "",
                keywords: ["gutter"],
                keys: ["editor.showLineNumbers"],
            }
            VimMode "editor.vim-mode" {
                label: "Vim mode",
                description: "Use Vim motions, modes, and command-line actions in the editor.",
                keywords: ["vi", "modal editing", "keybindings"],
                keys: ["editor.vimMode"],
            }
        }
        "Images and Attachments" {
            ImageStorage "editor.image-storage" {
                label: "Where to keep images",
                description: "",
                keywords: ["attachments", "paste images", "dropped images", "assets"],
                keys: ["editor.imageStorageLocation"],
            }
            ImageFolder "editor.image-folder" {
                label: "Custom image folder",
                description: "Images will be saved relative to the active vault.",
                keywords: ["attachments folder", "assets folder"],
                keys: ["editor.imageStorageCustomPath"],
            }
        }
        "Indentation" {
            TabSize "editor.tab-size" {
                label: "Tab size",
                description: "",
                keywords: ["indent width", "indentation"],
                keys: ["editor.tabSize"],
            }
            UseSpaces "editor.use-spaces" {
                label: "Use spaces instead of tabs",
                description: "",
                keywords: ["soft tabs", "indentation"],
                keys: ["editor.useSpaces"],
            }
        }
    }
    Notifications {
        "This Computer" {
            NotificationPermission "notifications.permission" {
                label: "System permission",
                description: "Allow Pitaya to show notifications on this device.",
                keywords: ["allow", "system settings", "alerts", "permission"],
                keys: [],
            }
        }
        "Tasks" {
            TaskReminders "notifications.task-reminders" {
                label: "Task reminders",
                description: "For tasks with a date and a reminder.",
                keywords: ["todo", "tasks", "alarm", "remind"],
                keys: ["tasks.remindersEnabled"],
            }
            DefaultReminder "notifications.default-reminder" {
                label: "Default reminder",
                description: "Used when a task has a time.",
                keywords: ["before", "minutes", "remind"],
                keys: ["tasks.defaultReminder"],
            }
            UntimedReminder "notifications.untimed-reminder" {
                label: "Tasks without a time",
                description: "Remind on the due day at this time.",
                keywords: ["morning", "all day", "remind"],
                keys: ["tasks.untimedReminderTime"],
            }
        }
        "Daily Digest" {
            DailyDigest "notifications.digest" {
                label: "Daily digest",
                description: "One summary of today and overdue tasks.",
                keywords: ["summary", "morning", "today", "agenda"],
                keys: ["tasks.digestEnabled", "tasks.digestTime"],
            }
        }
        "Delivery" {
            Mentions "notifications.mentions" {
                label: "Mentions and comments",
                description: "When someone @mentions you or replies in a thread.",
                keywords: ["mention", "comment", "reply", "thread"],
                keys: ["tasks.mentionsEnabled"],
            }
            QuietHours "notifications.quiet-hours" {
                label: "Quiet hours",
                description: "Reminders wait until quiet hours end.",
                keywords: ["do not disturb", "night", "sleep", "focus"],
                keys: ["tasks.quietHoursEnabled", "tasks.quietHoursStart", "tasks.quietHoursEnd"],
            }
            NotificationSound "notifications.sound" {
                label: "Play a sound",
                description: "",
                keywords: ["audio", "silent", "mute"],
                keys: ["tasks.sound"],
            }
        }
    }
    Templates {
        "Defaults" {
            DailyNotesTemplate "templates.daily-template" {
                label: "Template of daily notes",
                description: "Template used for new daily notes.",
                keywords: ["daily note", "template"],
                keys: ["dailyNotes.templateId"],
            }
            TeamTemplates "templates.show-team" {
                label: "Show team templates",
                description: "Templates shared with your groups appear in the pickers.",
                keywords: ["team", "shared", "group"],
                keys: ["templates.showTeam"],
            }
        }
    }
    ImportExport {
        "Import" {
            ImportObsidian "import-export.obsidian" {
                label: "Obsidian vault",
                description: "Copy notes, attachments, bookmarks, templates, and settings from Obsidian.",
                keywords: ["obsidian", "migrate", "vault", "wikilinks"],
                keys: [],
            }
            ImportNotion "import-export.notion" {
                label: "Notion export",
                description: "Copy the pages, files, and links of a zip that Notion exported as HTML.",
                keywords: ["notion", "migrate", "workspace", "zip", "html"],
                keys: [],
            }
            ImportFiles "import-export.batch-import" {
                label: "Files",
                description: "CSV, HTML, and PDF files are imported in parallel.",
                keywords: ["csv", "html", "pdf", "import files"],
                keys: [],
            }
        }
        "Export" {
            ExportNote "import-export.export-note" {
                label: "The open note",
                description: "",
                keywords: ["export", "html", "pdf", "csv", "print"],
                keys: [],
            }
        }
        "Daily Notes" {
            DailyNotesFolder "templates.daily-folder" {
                label: "Folder",
                description: "Where new daily notes are created.",
                keywords: ["daily notes folder", "daily note", "journal", "today"],
                keys: ["dailyNotes.folder"],
            }
            DailyNotesFormat "templates.daily-format" {
                label: "Date format",
                description: "File name pattern, such as yyyy-MM-dd.",
                keywords: ["daily note", "date", "file name"],
                keys: ["dailyNotes.format"],
            }
        }
    }
    Plugins {
        "Plugins From Other People" {
            AllowCommunityPlugins "plugins.allow-community" {
                label: "Allow plugins from other people",
                description: "",
                keywords: ["third-party", "extensions", "allow", "safety"],
                keys: ["plugins.allowCommunity"],
            }
        }
        "Core Plugins" {
            CorePlugins "plugins.core" {
                label: "Core plugins",
                description: "Built-in plugin modules shipped with Pitaya.",
                keywords: ["extensions", "built-in"],
                keys: [],
            }
        }
        "Installed Plugins" {
            CommunityPlugins "plugins.community" {
                label: "Installed plugins",
                description: "The plugins in this vault.",
                keywords: ["extensions", "marketplace", "install"],
                keys: [],
            }
        }
    }
}
