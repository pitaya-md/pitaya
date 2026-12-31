use editor::actions::InsertTab;
use gpui::{App, Context, Window, actions};
use settings::EditorSettings;
use ui::{IconName, ModalKind};

use crate::{
    commands::{Command, Commands, KeyScope, MenuName},
    file_tree::FileTree,
    registry::IdTaken,
    workspace_view::Workspace,
};

actions!(
    workspace,
    [
        /// Makes an empty note next to the open or selected one.
        NewNote,
        /// Makes a folder next to the open or selected note.
        NewFolder,
        /// Opens another window.
        NewWindow,
        /// Asks for a folder and opens it as a vault.
        OpenVault,
        /// Asks for a name and a place, and makes a new vault there.
        CreateVault,
        /// Saves the open note now.
        Save,
        /// Closes the open tab.
        CloseTab,
        /// Closes the tabs of the pane that are neither open nor pinned.
        CloseOtherTabs,
        /// Closes the tabs after the open one that are not pinned.
        CloseTabsToRight,
        /// Keeps the open tab from being closed, or lets it close again.
        TogglePinnedTab,
        /// Closes the vault and leaves the window for another one.
        CloseVault,
        /// Finds a vault that was open before.
        SwitchVault,
        /// Asks where the folder of the open vault is now, after another program moved it.
        LocateVault,
        /// Closes the window.
        CloseWindow,
        /// Puts the window into the Dock or the taskbar.
        MinimizeWindow,
        /// Gives the window the size that fits its screen, or its own size again.
        ZoomWindow,
        /// Fills the screen with the window, or gives it its own size again.
        ToggleFullScreen,
        /// Opens the documentation in the browser.
        OpenHelp,
        /// Opens the settings at the shortcuts.
        ShowShortcuts,
        /// Opens the tab again that was closed last.
        ReopenTab,
        /// Shows the next tab of the pane.
        NextTab,
        /// Shows the previous tab of the pane.
        PreviousTab,
        /// Shows the tab that was used before this one.
        NextRecentTab,
        /// Goes the other way through the tabs that were used last.
        PreviousRecentTab,
        /// Shows the open note in a new pane on the right too.
        SplitRight,
        /// Shows the open note in a new pane below too.
        SplitDown,
        /// Moves the open tab to the next pane, or to a new one.
        MoveTabToNextPane,
        /// Moves the focus to the next pane.
        FocusNextPane,
        /// Shows the note again that was there before.
        GoBack,
        /// Takes a step back again.
        GoForward,
        /// Shows or hides the left sidebar.
        ToggleSidebar,
        /// Shows or hides the right sidebar.
        ToggleRightSidebar,
        /// Shows only the note, or everything around it again.
        ToggleWritingMode,
        /// Chooses the view of the left sidebar from a menu, or from a button for each.
        ToggleSidebarViewMenu,
        /// Moves the focus to the file tree.
        FocusSidebar,
        /// Finds a note by its name.
        OpenQuickSwitcher,
        /// Finds a command by its name.
        OpenCommandPalette,
        /// Finds notes by their text.
        SearchVault,
        /// Shows what narrows the search in the text of notes, and the orders of its results.
        FilterSearch,
        /// Gives the open or selected file another name.
        Rename,
        /// Makes a copy of the open or selected file.
        Duplicate,
        /// Moves the open or selected file to the trash of the vault.
        MoveToTrash,
        /// Shows the open or selected file in Finder.
        RevealInFinder,
        /// Copies the path of the open or selected file in the vault.
        CopyPath,
        /// Copies the full path of the open or selected file.
        CopyFullPath,
        /// Opens the selected note in a new pane.
        OpenToSide,
        /// Shows the text of a file that opens as something else, such as a database.
        OpenAsNote,
        /// Lists the texts that could not go into their note.
        ShowRecoveredTexts,
        /// Makes the text of notes larger.
        IncreaseFontSize,
        /// Makes the text of notes smaller.
        DecreaseFontSize,
        /// Gives the text of notes the size of the theme.
        ResetFontSize,
        /// Always uses the light look.
        UseLightAppearance,
        /// Always uses the dark look.
        UseDarkAppearance,
        /// Follows the look of the system.
        UseSystemAppearance,
        /// Opens the settings window.
        OpenSettings,
        /// Saves everything and ends the app.
        Quit,
    ]
);

/// Shows a panel and moves the focus into it. It has the id of its [`PanelKind`](crate::PanelKind).
#[derive(Clone, Debug, PartialEq, gpui::Action)]
#[action(namespace = workspace, no_json)]
pub struct ShowPanel(pub std::sync::Arc<str>);

/// Opens a file of the vault, for a window that is not the one of the vault.
#[derive(Clone, Debug, PartialEq, gpui::Action)]
#[action(namespace = workspace, no_json)]
pub struct OpenFile(pub vault::VaultPath);

/// Opens a vault of the list of recent ones.
#[derive(Clone, Debug, PartialEq, gpui::Action)]
#[action(namespace = workspace, no_json)]
pub struct OpenRecentVault(pub std::path::PathBuf);

pub(crate) const FILE_TREE: &str = "FileTree";

pub(crate) fn register(cx: &mut App) -> Result<(), IdTaken> {
    use MenuName::{Edit, File, Format, Help, View, Window};
    use editor::actions as edit;
    use markdown_ui::actions as format;

    let commands = [
        Command::new("file.new", "New Note", NewNote)
            .creates()
            .keys("cmd-n")
            .menu(File, 0)
            .file_menu(0)
            .icon(IconName::PencilLine),
        Command::new("file.new-folder", "New Folder", NewFolder)
            .creates()
            .menu(File, 0)
            .place_menu(0)
            .icon(IconName::FolderPlus),
        Command::new("window.new", "New Window", NewWindow)
            .creates()
            .keys("cmd-shift-n")
            .menu(File, 0),
        Command::new("vault.add", "Open Vault…", OpenVault)
            .keys("cmd-shift-o")
            .menu(File, 1),
        Command::new("vault.create", "New Vault…", CreateVault)
            .creates()
            .menu(File, 1),
        Command::new("vault.switch", "Switch Vault…", SwitchVault)
            .menu(File, 1)
            .icon(IconName::CaretUpDown),
        Command::new("vault.close", "Close Vault", CloseVault).menu(File, 1),
        Command::new("file.save", "Save", Save)
            .keys("cmd-s")
            .menu(File, 3),
        Command::new("file-explorer.rename", "Rename…", Rename)
            .keys("f2")
            .menu(File, 4)
            .file_menu(1)
            .icon(IconName::Pencil),
        Command::new("file.duplicate", "Duplicate", Duplicate)
            .menu(File, 4)
            .file_menu(1),
        Command::new("file.reveal", ui::REVEAL_LABEL, RevealInFinder)
            .keys("cmd-alt-r")
            .menu(File, 4)
            .file_menu(1)
            .icon(IconName::ExternalLink),
        Command::new("file.copy-relative-path", "Copy Path", CopyPath)
            .menu(File, 4)
            .file_menu(1),
        Command::new("file.copy-absolute-path", "Copy Full Path", CopyFullPath)
            .keys("cmd-alt-c")
            .menu(File, 4)
            .file_menu(1),
        Command::new("file-explorer.delete", "Move to Trash", MoveToTrash)
            .scope(KeyScope::FileTree)
            .keys("cmd-backspace")
            .menu(File, 5)
            .file_menu(Command::LAST_FILE_GROUP)
            .icon(IconName::Trash)
            .destructive(),
        Command::new(
            "vault.show-recovered",
            "Show Recovered Texts",
            ShowRecoveredTexts,
        )
        .menu(File, 5),
        Command::in_workspace("file.change-icon", "Change Icon…", change_icon)
            .menu(File, 4)
            .more_menu(4)
            .icon(IconName::FaceSmile),
    ];
    Commands::register("File", commands, cx)?;
    let back = Command::new("navigate.back", "Back", GoBack);
    let forward = Command::new("navigate.forward", "Forward", GoForward);
    let (back, forward) = if cx.platform_info().is_mac() {
        (back.keys("cmd-alt-left"), forward.keys("cmd-alt-right"))
    } else {
        let back = back.keys("alt-left").yielding_to_focus();
        (back, forward.keys("alt-right").yielding_to_focus())
    };
    let commands = [
        Command::in_workspace("tabs.new", "New Tab…", |workspace, window, cx| {
            workspace.open_quick_switcher(window, cx);
        })
        .menu(File, 2),
        Command::new("navigate.quick-finder", "Go to Note…", OpenQuickSwitcher)
            .keys("cmd-o")
            .menu(File, 2),
        Command::new("view.search", "Search in Vault…", SearchVault)
            .keys("cmd-shift-f")
            .menu(File, 2)
            .icon(IconName::Search),
        Command::new(
            "view.filter-search",
            "Filter and Sort Search…",
            FilterSearch,
        )
        .scope(KeyScope::Search)
        .keys("cmd-alt-f")
        .menu(File, 2)
        .icon(IconName::ListFilter),
        Command::new(
            "navigate.command-palette",
            "Command Palette…",
            OpenCommandPalette,
        )
        .keys("cmd-p")
        .menu(View, 0),
        Command::new("view.files", "Show Files", ShowPanel(FileTree::ID.into())).menu(View, 1),
        Command::new("navigate.focus-files", "Focus File Tree", FocusSidebar)
            .keys("cmd-shift-e")
            .menu(View, 1),
        back.menu(View, 1).icon(IconName::ChevronLeft),
        forward.menu(View, 1).icon(IconName::ChevronRight),
    ];
    Commands::register("Navigate", commands, cx)?;
    let commands = [
        Command::new("file.close-tab", "Close Tab", CloseTab)
            .keys("cmd-w")
            .menu(File, 3),
        Command::new("file.reopen-closed", "Reopen Closed Tab", ReopenTab)
            .keys("cmd-shift-t")
            .menu(File, 3),
        Command::new("tabs.close-others", "Close Other Tabs", CloseOtherTabs).menu(File, 3),
        Command::new(
            "tabs.close-to-right",
            "Close Tabs to the Right",
            CloseTabsToRight,
        )
        .menu(File, 3),
        Command::new("tabs.toggle-pin", "Pin Tab", TogglePinnedTab)
            .menu(Window, 2)
            .icon(IconName::Pin),
        Command::new("tabs.next", "Show Next Tab", NextTab)
            .keys("ctrl-tab")
            .keys("cmd-}")
            .menu(Window, 1),
        Command::new("tabs.previous", "Show Previous Tab", PreviousTab)
            .keys("ctrl-shift-tab")
            .keys("cmd-{")
            .menu(Window, 1),
        Command::new("navigate.mru-next", "Show Next Recent Tab", NextRecentTab),
        Command::new(
            "navigate.mru-prev",
            "Show Previous Recent Tab",
            PreviousRecentTab,
        ),
        Command::new("file.open-in-right-split", "Split Right", SplitRight)
            .keys("cmd-\\")
            .menu(View, 2),
        Command::new("tabs.split-down", "Split Down", SplitDown).menu(View, 2),
        Command::new("file-explorer.open-to-side", "Open to the Side", OpenToSide)
            .scope(KeyScope::FileTree)
            .keys("cmd-enter")
            .file_menu(0),
        Command::new("file.open-as-note", "Open as Note", OpenAsNote)
            .menu(File, 4)
            .file_menu(0),
        Command::new(
            "tabs.move-to-next-pane",
            "Move Tab to Next Pane",
            MoveTabToNextPane,
        )
        .menu(View, 2),
        Command::new("navigate.focus-next-pane", "Focus Next Pane", FocusNextPane)
            .keys("cmd-k cmd-right")
            .menu(Window, 1),
    ];
    Commands::register("Tabs", commands, cx)?;
    let commands = (1..=9).map(|number| {
        let show = move |workspace: &mut Workspace, window: &mut _, cx: &mut Context<Workspace>| {
            let pane = workspace.pane().clone();
            pane.update(cx, |pane, cx| pane.activate(number - 1, window, cx));
        };
        let (id, label) = (
            format!("navigate.tab-{number}"),
            format!("Go to Tab {number}"),
        );
        Command::in_workspace(id, label, show)
            .keys(format!("cmd-{number}"))
            .menu(Window, 2)
            .submenu("Go to Tab")
    });
    Commands::register("Tabs", commands, cx)?;
    let commands = [
        Command::new("view.toggle-sidebar", "Toggle Sidebar", ToggleSidebar)
            .keys("cmd-[")
            .keys("cmd-ctrl-s")
            .yielding_to_focus()
            .menu(View, 1)
            .icon(IconName::PanelLeft),
        Command::new(
            "view.toggle-right-sidebar",
            "Toggle Right Sidebar",
            ToggleRightSidebar,
        )
        .keys("cmd-]")
        .yielding_to_focus()
        .menu(View, 1)
        .icon(IconName::PanelRight),
        Command::new(
            "view.toggle-writing-mode",
            "Toggle Writing Mode",
            ToggleWritingMode,
        )
        .keys("cmd-.")
        .menu(View, 1),
        Command::new(
            "view.toggle-sidebar-view-menu",
            "Toggle Sidebar View Menu",
            ToggleSidebarViewMenu,
        )
        .menu(View, 1),
        Command::new(
            "editor.toggle-mode",
            "Toggle Reading View",
            format::ToggleReading,
        )
        .scope(KeyScope::Note)
        .keys("cmd-e")
        .menu(View, 3)
        .icon(IconName::BookOpen),
        Command::new(
            "editor.toggle-source",
            "Toggle Source Mode",
            format::ToggleSource,
        )
        .scope(KeyScope::Note)
        .menu(View, 3)
        .icon(IconName::Code),
        Command::new("view.zoom-in", "Increase Text Size", IncreaseFontSize)
            .keys("cmd-=")
            .keys("cmd-+")
            .menu(View, 3),
        Command::new("view.zoom-out", "Decrease Text Size", DecreaseFontSize)
            .keys("cmd--")
            .menu(View, 3),
        Command::new("view.zoom-reset", "Reset Text Size", ResetFontSize)
            .keys("cmd-0")
            .menu(View, 3),
        Command::new(
            "appearance.use-light",
            "Use Light Appearance",
            UseLightAppearance,
        )
        .menu(View, 4),
        Command::new(
            "appearance.use-dark",
            "Use Dark Appearance",
            UseDarkAppearance,
        )
        .menu(View, 4),
        Command::new(
            "appearance.use-system",
            "Use System Appearance",
            UseSystemAppearance,
        )
        .menu(View, 4),
    ];
    Commands::register("View", commands, cx)?;
    let toggle = |id: &'static str, label: &'static str, change: fn(&mut EditorSettings)| {
        let toggle = move |workspace: &mut Workspace, _: &mut _, cx: &mut Context<Workspace>| {
            workspace.change_settings(move |settings| change(&mut settings.editor), cx);
        };
        let command = Command::in_workspace(id, label, toggle);
        command.menu(View, 3).submenu("Editor")
    };
    let commands = [
        toggle("editor.toggle-word-wrap", "Toggle Word Wrap", |editor| {
            editor.word_wrap = !editor.word_wrap;
        }),
        toggle(
            "editor.toggle-line-numbers",
            "Toggle Line Numbers",
            |editor| {
                editor.show_line_numbers = !editor.show_line_numbers;
            },
        ),
        toggle("editor.toggle-folding", "Toggle Folding", |editor| {
            editor.folding = !editor.folding;
        }),
        toggle(
            "editor.toggle-formatting-toolbar",
            "Toggle Formatting Toolbar",
            |editor| editor.markdown_toolbar = !editor.markdown_toolbar,
        ),
        toggle(
            "editor.toggle-slash-commands",
            "Toggle Slash Commands",
            |editor| {
                editor.slash_commands = !editor.slash_commands;
            },
        ),
        toggle("editor.toggle-vim-mode", "Toggle Vim Mode", |editor| {
            editor.vim_mode = !editor.vim_mode;
        }),
    ];
    Commands::register("Editor", commands, cx)?;
    let commands = [
        Command::new("edit.undo", "Undo", edit::Undo)
            .menu(Edit, 0)
            .fixed(),
        Command::new("edit.redo", "Redo", edit::Redo)
            .menu(Edit, 0)
            .fixed(),
        Command::new("edit.cut", "Cut", edit::Cut)
            .menu(Edit, 1)
            .fixed(),
        Command::new("edit.copy", "Copy", edit::Copy)
            .menu(Edit, 1)
            .fixed(),
        Command::new("edit.paste", "Paste", edit::Paste)
            .menu(Edit, 1)
            .fixed(),
        Command::new(
            "edit.paste-as-plain-text",
            "Paste as Plain Text",
            edit::PasteAsPlainText,
        )
        .keys("cmd-shift-v")
        .menu(Edit, 1),
        Command::new("edit.select-all", "Select All", edit::SelectAll)
            .menu(Edit, 1)
            .fixed(),
        Command::new("editor.copy-line", "Copy Line", edit::CopyLine).menu(Edit, 2),
        Command::new(
            "editor.duplicate-line",
            "Duplicate Line",
            edit::DuplicateLine,
        )
        .menu(Edit, 2),
    ];
    Commands::register("Edit", commands, cx)?;
    let commands = [
        Command::new("editor.find", "Find…", format::Find).keys("cmd-f"),
        Command::new(
            "editor.find-and-replace",
            "Find and Replace…",
            format::FindAndReplace,
        )
        .keys("cmd-alt-f"),
        Command::new("editor.find-next", "Find Next", format::FindNext).keys("cmd-g"),
        Command::new(
            "editor.find-previous",
            "Find Previous",
            format::FindPrevious,
        )
        .keys("cmd-shift-g"),
        Command::new(
            "editor.use-selection-for-find",
            "Use Selection for Find",
            format::UseSelectionForFind,
        )
        .keys("cmd-alt-e"),
    ];
    let commands = commands.map(|command| {
        let command = command.scope(KeyScope::Note);
        command.menu(Edit, 2).submenu("Find")
    });
    Commands::register("Find", commands, cx)?;
    let commands = [
        Command::new("format.bold", "Bold", format::ToggleStrong)
            .keys("cmd-b")
            .menu(Format, 0),
        Command::new("format.italic", "Italic", format::ToggleEmphasis)
            .keys("cmd-i")
            .menu(Format, 0),
        Command::new(
            "format.strikethrough",
            "Strikethrough",
            format::ToggleStrikethrough,
        )
        .keys("cmd-shift-x")
        .menu(Format, 0),
        Command::new("format.highlight", "Highlight", format::ToggleHighlight)
            .keys("cmd-shift-h")
            .menu(Format, 0),
        Command::new("format.inline-code", "Inline Code", format::ToggleCode)
            .keys("cmd-shift-c")
            .menu(Format, 0),
        Command::new("format.link", "Insert Link", format::ToggleLink)
            .keys("cmd-k")
            .menu(Format, 0),
        Command::new("format.inline-math", "Inline Formula", format::ToggleMath).menu(Format, 0),
        Command::new("format.heading-1", "Heading 1", format::ToggleHeading1)
            .keys("cmd-alt-1")
            .menu(Format, 1),
        Command::new("format.heading-2", "Heading 2", format::ToggleHeading2)
            .keys("cmd-alt-2")
            .menu(Format, 1),
        Command::new("format.heading-3", "Heading 3", format::ToggleHeading3)
            .keys("cmd-alt-3")
            .menu(Format, 1),
        Command::new("format.heading-4", "Heading 4", format::ToggleHeading4)
            .keys("cmd-alt-4")
            .menu(Format, 1),
        Command::new("format.heading-5", "Heading 5", format::ToggleHeading5)
            .keys("cmd-alt-5")
            .menu(Format, 1),
        Command::new("format.heading-6", "Heading 6", format::ToggleHeading6)
            .keys("cmd-alt-6")
            .menu(Format, 1),
        Command::new(
            "editor.turn-into-text",
            "Turn into Text",
            format::TurnIntoText,
        )
        .menu(Format, 1),
        Command::new(
            "format.unordered-list",
            "Bulleted List",
            format::ToggleBulletedList,
        )
        .menu(Format, 2),
        Command::new(
            "format.ordered-list",
            "Numbered List",
            format::ToggleNumberedList,
        )
        .menu(Format, 2),
        Command::new("format.task", "Task", format::ToggleTask)
            .keys("cmd-shift-l")
            .menu(Format, 2),
        Command::new(
            "format.task-list",
            "Task List / Toggle Done",
            format::ToggleTaskDone,
        )
        .keys("cmd-l")
        .menu(Format, 2),
        Command::new("format.blockquote", "Quote", format::ToggleQuote).menu(Format, 2),
        Command::new("format.code-block", "Code Block", format::InsertCodeBlock)
            .menu(Format, 3)
            .submenu("Insert"),
        Command::new(
            "format.math-block",
            "Formula Block",
            format::InsertMathBlock,
        )
        .menu(Format, 3)
        .submenu("Insert"),
        Command::new("format.callout", "Callout", format::InsertCallout)
            .menu(Format, 3)
            .submenu("Insert"),
        Command::new("format.table", "Table", format::InsertTable)
            .keys("cmd-shift-y")
            .menu(Format, 3)
            .submenu("Insert"),
        Command::new("format.image", "Image", format::InsertImage)
            .keys("cmd-shift-k")
            .menu(Format, 3)
            .submenu("Insert"),
        Command::new(
            "table.add-row-above",
            "Add Row Above",
            format::AddTableRowAbove,
        )
        .menu(Format, 4)
        .submenu("Table"),
        Command::new(
            "table.add-row-below",
            "Add Row Below",
            format::AddTableRowBelow,
        )
        .menu(Format, 4)
        .submenu("Table"),
        Command::new(
            "table.add-row-end",
            "Add Row at End",
            format::AddTableRowAtEnd,
        )
        .menu(Format, 4)
        .submenu("Table"),
        Command::new(
            "table.add-column-left",
            "Add Column Left",
            format::AddTableColumnLeft,
        )
        .menu(Format, 4)
        .submenu("Table"),
        Command::new(
            "table.add-column-right",
            "Add Column Right",
            format::AddTableColumnRight,
        )
        .menu(Format, 4)
        .submenu("Table"),
        Command::new(
            "table.add-column-end",
            "Add Column at End",
            format::AddTableColumnAtEnd,
        )
        .menu(Format, 4)
        .submenu("Table"),
        Command::new(
            "table.duplicate-row",
            "Duplicate Row",
            format::DuplicateTableRow,
        )
        .menu(Format, 4)
        .submenu("Table"),
        Command::new(
            "table.duplicate-column",
            "Duplicate Column",
            format::DuplicateTableColumn,
        )
        .menu(Format, 4)
        .submenu("Table"),
        Command::new("table.move-row-up", "Move Row Up", format::MoveTableRowUp)
            .menu(Format, 4)
            .submenu("Table"),
        Command::new(
            "table.move-row-down",
            "Move Row Down",
            format::MoveTableRowDown,
        )
        .menu(Format, 4)
        .submenu("Table"),
        Command::new(
            "table.move-column-left",
            "Move Column Left",
            format::MoveTableColumnLeft,
        )
        .menu(Format, 4)
        .submenu("Table"),
        Command::new(
            "table.move-column-right",
            "Move Column Right",
            format::MoveTableColumnRight,
        )
        .menu(Format, 4)
        .submenu("Table"),
        Command::new(
            "table.align-left",
            "Align Column Left",
            format::AlignTableColumnLeft,
        )
        .menu(Format, 4)
        .submenu("Table"),
        Command::new(
            "table.align-center",
            "Align Column Center",
            format::AlignTableColumnCenter,
        )
        .menu(Format, 4)
        .submenu("Table"),
        Command::new(
            "table.align-right",
            "Align Column Right",
            format::AlignTableColumnRight,
        )
        .menu(Format, 4)
        .submenu("Table"),
        Command::new("table.copy-row", "Copy Row", format::CopyTableRow)
            .menu(Format, 4)
            .submenu("Table"),
        Command::new("table.copy-column", "Copy Column", format::CopyTableColumn)
            .menu(Format, 4)
            .submenu("Table"),
        Command::new("table.copy", "Copy Table", format::CopyTable)
            .menu(Format, 4)
            .submenu("Table"),
        Command::new(
            "table.copy-markdown",
            "Copy Table as Markdown",
            format::CopyTableAsMarkdown,
        )
        .menu(Format, 4)
        .submenu("Table"),
        Command::new("table.clear-cell", "Clear Cell", format::ClearTableCell)
            .menu(Format, 4)
            .submenu("Table"),
        Command::new("table.delete-row", "Delete Row", format::DeleteTableRow)
            .menu(Format, 4)
            .submenu("Table"),
        Command::new(
            "table.delete-column",
            "Delete Column",
            format::DeleteTableColumn,
        )
        .menu(Format, 4)
        .submenu("Table"),
        Command::new("table.delete", "Delete Table", format::DeleteTable)
            .menu(Format, 4)
            .submenu("Table"),
        Command::new("editor.indent", "Indent", InsertTab)
            .keys("tab")
            .menu(Format, 4),
        Command::new("editor.outdent", "Outdent", format::Outdent)
            .keys("shift-tab")
            .menu(Format, 4),
        Command::new(
            "editor.insert-line-break",
            "Insert Line Break",
            format::InsertLineBreak,
        )
        .keys("shift-enter"),
        Command::new("editor.toggle-fold", "Toggle Fold", format::ToggleFold)
            .keys("cmd-alt-[")
            .menu(Format, 5)
            .submenu("Folding"),
        Command::new("editor.unfold-current", "Unfold", format::Unfold)
            .keys("cmd-alt-]")
            .menu(Format, 5)
            .submenu("Folding"),
        Command::new("editor.fold-all", "Fold All", format::FoldAll)
            .menu(Format, 5)
            .submenu("Folding"),
        Command::new("editor.unfold-all", "Unfold All", format::UnfoldAll)
            .menu(Format, 5)
            .submenu("Folding"),
    ];
    let commands = commands.map(|command| command.scope(KeyScope::Editor));
    Commands::register("Format", commands, cx)?;
    let commands = [
        Command::new("window.close", "Close Window", CloseWindow)
            .keys("cmd-shift-w")
            .menu(File, 3),
        Command::new("window.minimize", "Minimize", MinimizeWindow)
            .keys("cmd-m")
            .menu(Window, 0),
        Command::new("window.zoom", "Zoom", ZoomWindow).menu(Window, 0),
        Command::new(
            "window.toggle-full-screen",
            "Toggle Full Screen",
            ToggleFullScreen,
        )
        .keys(if cx.platform_info().is_mac() {
            "cmd-ctrl-f"
        } else {
            "f11"
        })
        .menu(View, 5),
        Command::new("app.settings", "Settings…", OpenSettings)
            .keys("cmd-,")
            .icon(IconName::Settings),
        Command::new("app.quit", "Quit Pitaya", Quit).keys("cmd-q"),
    ];
    Commands::register("App", commands, cx)?;
    let commands = [
        Command::new("help.open-docs", "Pitaya Help", OpenHelp).menu(Help, 0),
        Command::new(
            "help.keyboard-shortcuts",
            "Keyboard Shortcuts",
            ShowShortcuts,
        )
        .menu(Help, 0),
    ];
    Commands::register("Help", commands, cx)?;
    Ok(())
}

/// Asks for the icon of the note in the active tab, unless the note cannot be changed.
fn change_icon(workspace: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>) {
    let note = workspace.pane().read(cx).active_note();
    let note = note.filter(|note| !note.read(cx).document().read(cx).is_read_only());
    let Some(header) = note.and_then(|note| note.read(cx).header().cloned()) else {
        return;
    };
    let picker = header.update(cx, |header, cx| header.icon_picker(true, window, cx));
    workspace.open_modal(ModalKind::Command, "Change Icon", picker, window, cx);
}
