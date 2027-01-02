use editor::actions::InsertTab;
use gpui::{App, Context, Window, actions};
use language::{Text, tr};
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
        /// Copies the open file into the vault, when it is in none.
        AddToVault,
        /// Copies the path of the open or selected file in the vault.
        CopyPath,
        /// Copies the full path of the open or selected file.
        CopyFullPath,
        /// Opens the selected files in new tabs.
        OpenInNewTab,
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

    let trash = Command::new("file-explorer.delete", tr!("Move to Trash"), MoveToTrash)
        .scope(KeyScope::FileTree)
        .keys("cmd-backspace");
    let trash = match cx.platform_info().is_mac() {
        true => trash,
        false => trash.keys("delete"),
    };
    let commands = [
        Command::new("file.new", tr!("New Note"), NewNote)
            .creates()
            .keys("cmd-n")
            .menu(File, 0)
            .file_menu(0)
            .icon(IconName::PencilLine),
        Command::new("file.new-folder", tr!("New Folder"), NewFolder)
            .creates()
            .menu(File, 0)
            .place_menu(0)
            .icon(IconName::FolderPlus),
        Command::new("window.new", tr!("New Window"), NewWindow)
            .creates()
            .keys("cmd-shift-n")
            .menu(File, 0),
        Command::new("vault.add", tr!("Open Vault…"), OpenVault)
            .keys("cmd-shift-o")
            .menu(File, 1),
        Command::new("vault.create", tr!("New Vault…"), CreateVault)
            .creates()
            .menu(File, 1),
        Command::new("vault.switch", tr!("Switch Vault…"), SwitchVault)
            .menu(File, 1)
            .icon(IconName::CaretUpDown),
        Command::new("vault.close", tr!("Close Vault"), CloseVault).menu(File, 1),
        Command::new("file.save", tr!("Save"), Save)
            .keys("cmd-s")
            .menu(File, 3),
        Command::new("file-explorer.rename", tr!("Rename…"), Rename)
            .keys("f2")
            .menu(File, 4)
            .file_menu(1)
            .icon(IconName::Pencil),
        Command::new("file.duplicate", tr!("Duplicate"), Duplicate)
            .menu(File, 4)
            .file_menu(1),
        Command::new("file.reveal", ui::REVEAL_LABEL, RevealInFinder)
            .keys("cmd-alt-r")
            .menu(File, 4)
            .file_menu(1)
            .icon(IconName::ExternalLink),
        Command::new("file.copy-relative-path", tr!("Copy Path"), CopyPath)
            .menu(File, 4)
            .file_menu(1),
        Command::new(
            "file.copy-absolute-path",
            tr!("Copy Full Path"),
            CopyFullPath,
        )
        .keys("cmd-alt-c")
        .menu(File, 4)
        .file_menu(1),
        Command::new("file.add-to-vault", tr!("Add to Vault"), AddToVault)
            .offered_when(|workspace, cx| workspace.pane().read(cx).shows_outside_file())
            .icon(IconName::FolderPlus),
        trash
            .menu(File, 5)
            .file_menu(Command::LAST_FILE_GROUP)
            .icon(IconName::Trash)
            .destructive(),
        Command::new(
            "vault.show-recovered",
            tr!("Show Recovered Texts"),
            ShowRecoveredTexts,
        )
        .menu(File, 5),
        Command::in_workspace("file.change-icon", tr!("Change Icon…"), change_icon)
            .menu(File, 4)
            .more_menu(4)
            .icon(IconName::FaceSmile),
    ];
    Commands::register(tr!("File"), commands, cx)?;
    let back = Command::new("navigate.back", tr!("Back"), GoBack);
    let forward = Command::new("navigate.forward", tr!("Forward"), GoForward);
    let (back, forward) = if cx.platform_info().is_mac() {
        (back.keys("cmd-alt-left"), forward.keys("cmd-alt-right"))
    } else {
        let back = back.keys("alt-left").yielding_to_focus();
        (back, forward.keys("alt-right").yielding_to_focus())
    };
    let commands = [
        Command::in_workspace("tabs.new", tr!("New Tab…"), |workspace, window, cx| {
            workspace.open_quick_switcher(window, cx);
        })
        .menu(File, 2),
        Command::new(
            "navigate.quick-finder",
            tr!("Go to Note…"),
            OpenQuickSwitcher,
        )
        .keys("cmd-o")
        .menu(File, 2),
        Command::new("view.search", tr!("Search in Vault…"), SearchVault)
            .keys("cmd-shift-f")
            .menu(File, 2)
            .icon(IconName::Search),
        Command::new(
            "view.filter-search",
            tr!("Filter and Sort Search…"),
            FilterSearch,
        )
        .scope(KeyScope::Search)
        .keys("cmd-alt-f")
        .menu(File, 2)
        .icon(IconName::ListFilter),
        Command::new(
            "navigate.command-palette",
            tr!("Command Palette…"),
            OpenCommandPalette,
        )
        .keys("cmd-p")
        .menu(View, 0),
        Command::new(
            "view.files",
            tr!("Show Files"),
            ShowPanel(FileTree::ID.into()),
        )
        .menu(View, 1),
        Command::new("navigate.focus-files", tr!("Focus File Tree"), FocusSidebar)
            .keys("cmd-shift-e")
            .menu(View, 1),
        back.menu(View, 1).icon(IconName::ChevronLeft),
        forward.menu(View, 1).icon(IconName::ChevronRight),
    ];
    Commands::register(tr!("Navigate"), commands, cx)?;
    let commands = [
        Command::new("file.close-tab", tr!("Close Tab"), CloseTab)
            .keys("cmd-w")
            .menu(File, 3),
        Command::new("file.reopen-closed", tr!("Reopen Closed Tab"), ReopenTab)
            .keys("cmd-shift-t")
            .menu(File, 3),
        Command::new("tabs.close-others", tr!("Close Other Tabs"), CloseOtherTabs).menu(File, 3),
        Command::new(
            "tabs.close-to-right",
            tr!("Close Tabs to the Right"),
            CloseTabsToRight,
        )
        .menu(File, 3),
        Command::new("tabs.toggle-pin", tr!("Pin Tab"), TogglePinnedTab)
            .menu(Window, 2)
            .icon(IconName::Pin),
        Command::new("tabs.next", tr!("Show Next Tab"), NextTab)
            .keys("ctrl-tab")
            .keys("cmd-}")
            .menu(Window, 1),
        Command::new("tabs.previous", tr!("Show Previous Tab"), PreviousTab)
            .keys("ctrl-shift-tab")
            .keys("cmd-{")
            .menu(Window, 1),
        Command::new(
            "navigate.mru-next",
            tr!("Show Next Recent Tab"),
            NextRecentTab,
        ),
        Command::new(
            "navigate.mru-prev",
            tr!("Show Previous Recent Tab"),
            PreviousRecentTab,
        ),
        Command::new("file.open-in-right-split", tr!("Split Right"), SplitRight)
            .keys("cmd-\\")
            .menu(View, 2),
        Command::new("tabs.split-down", tr!("Split Down"), SplitDown).menu(View, 2),
        Command::new(
            "file-explorer.open-in-new-tab",
            tr!("Open in New Tab"),
            OpenInNewTab,
        )
        .scope(KeyScope::FileTree)
        .keys("cmd-enter")
        .file_menu(0),
        Command::new(
            "file-explorer.open-to-side",
            tr!("Open to the Side"),
            OpenToSide,
        )
        .scope(KeyScope::FileTree)
        .keys("cmd-alt-enter")
        .file_menu(0),
        Command::new("file.open-as-note", tr!("Open as Note"), OpenAsNote)
            .menu(File, 4)
            .file_menu(0),
        Command::new(
            "tabs.move-to-next-pane",
            tr!("Move Tab to Next Pane"),
            MoveTabToNextPane,
        )
        .menu(View, 2),
        Command::new(
            "navigate.focus-next-pane",
            tr!("Focus Next Pane"),
            FocusNextPane,
        )
        .keys("cmd-k cmd-right")
        .menu(Window, 1),
    ];
    Commands::register(tr!("Tabs"), commands, cx)?;
    let commands = (1..=9).map(|number| {
        let show = move |workspace: &mut Workspace, window: &mut _, cx: &mut Context<Workspace>| {
            let pane = workspace.pane().clone();
            pane.update(cx, |pane, cx| pane.activate(number - 1, window, cx));
        };
        let (id, label) = (format!("navigate.tab-{number}"), tr!("Go to Tab {number}"));
        Command::in_workspace(id, label, show)
            .keys(format!("cmd-{number}"))
            .menu(Window, 2)
            .submenu(tr!("Go to Tab"))
    });
    Commands::register(tr!("Tabs"), commands, cx)?;
    let commands = [
        Command::new("view.toggle-sidebar", tr!("Toggle Sidebar"), ToggleSidebar)
            .keys("cmd-[")
            .keys("cmd-ctrl-s")
            .yielding_to_focus()
            .menu(View, 1)
            .icon(IconName::PanelLeft),
        Command::new(
            "view.toggle-right-sidebar",
            tr!("Toggle Right Sidebar"),
            ToggleRightSidebar,
        )
        .keys("cmd-]")
        .yielding_to_focus()
        .menu(View, 1)
        .icon(IconName::PanelRight),
        Command::new(
            "view.toggle-writing-mode",
            tr!("Toggle Writing Mode"),
            ToggleWritingMode,
        )
        .keys("cmd-.")
        .menu(View, 1),
        Command::new(
            "view.toggle-sidebar-view-menu",
            tr!("Toggle Sidebar View Menu"),
            ToggleSidebarViewMenu,
        )
        .menu(View, 1),
        Command::new(
            "editor.toggle-mode",
            tr!("Toggle Reading View"),
            format::ToggleReading,
        )
        .scope(KeyScope::Note)
        .keys("cmd-e")
        .menu(View, 3)
        .icon(IconName::BookOpen),
        Command::new(
            "editor.toggle-source",
            tr!("Toggle Source Mode"),
            format::ToggleSource,
        )
        .scope(KeyScope::Note)
        .menu(View, 3)
        .icon(IconName::Code),
        Command::new("view.zoom-in", tr!("Increase Text Size"), IncreaseFontSize)
            .keys("cmd-=")
            .keys("cmd-+")
            .menu(View, 3),
        Command::new("view.zoom-out", tr!("Decrease Text Size"), DecreaseFontSize)
            .keys("cmd--")
            .menu(View, 3),
        Command::new("view.zoom-reset", tr!("Reset Text Size"), ResetFontSize)
            .keys("cmd-0")
            .menu(View, 3),
        Command::new(
            "appearance.use-light",
            tr!("Use Light Appearance"),
            UseLightAppearance,
        )
        .menu(View, 4),
        Command::new(
            "appearance.use-dark",
            tr!("Use Dark Appearance"),
            UseDarkAppearance,
        )
        .menu(View, 4),
        Command::new(
            "appearance.use-system",
            tr!("Use System Appearance"),
            UseSystemAppearance,
        )
        .menu(View, 4),
    ];
    Commands::register(tr!("View"), commands, cx)?;
    let toggle = |id: &'static str, label: Text, change: fn(&mut EditorSettings)| {
        let toggle = move |workspace: &mut Workspace, _: &mut _, cx: &mut Context<Workspace>| {
            workspace.change_settings(move |settings| change(&mut settings.editor), cx);
        };
        let command = Command::in_workspace(id, label, toggle);
        command.menu(View, 3).submenu(tr!("Editor"))
    };
    let commands = [
        toggle(
            "editor.toggle-word-wrap",
            tr!("Toggle Word Wrap"),
            |editor| {
                editor.word_wrap = !editor.word_wrap;
            },
        ),
        toggle(
            "editor.toggle-line-numbers",
            tr!("Toggle Line Numbers"),
            |editor| {
                editor.show_line_numbers = !editor.show_line_numbers;
            },
        ),
        toggle("editor.toggle-folding", tr!("Toggle Folding"), |editor| {
            editor.folding = !editor.folding;
        }),
        toggle(
            "editor.toggle-formatting-toolbar",
            tr!("Toggle Formatting Toolbar"),
            |editor| editor.markdown_toolbar = !editor.markdown_toolbar,
        ),
        toggle(
            "editor.toggle-slash-commands",
            tr!("Toggle Slash Commands"),
            |editor| {
                editor.slash_commands = !editor.slash_commands;
            },
        ),
        toggle("editor.toggle-vim-mode", tr!("Toggle Vim Mode"), |editor| {
            editor.vim_mode = !editor.vim_mode;
        }),
    ];
    Commands::register(tr!("Editor"), commands, cx)?;
    let commands = [
        Command::new("edit.undo", tr!("Undo"), edit::Undo)
            .menu(Edit, 0)
            .fixed(),
        Command::new("edit.redo", tr!("Redo"), edit::Redo)
            .menu(Edit, 0)
            .fixed(),
        Command::new("edit.cut", tr!("Cut"), edit::Cut)
            .menu(Edit, 1)
            .fixed(),
        Command::new("edit.copy", tr!("Copy"), edit::Copy)
            .menu(Edit, 1)
            .fixed(),
        Command::new("edit.paste", tr!("Paste"), edit::Paste)
            .menu(Edit, 1)
            .fixed(),
        Command::new(
            "edit.paste-as-plain-text",
            tr!("Paste as Plain Text"),
            edit::PasteAsPlainText,
        )
        .keys("cmd-shift-v")
        .menu(Edit, 1),
        Command::new("edit.select-all", tr!("Select All"), edit::SelectAll)
            .menu(Edit, 1)
            .fixed(),
        Command::new("editor.copy-line", tr!("Copy Line"), edit::CopyLine).menu(Edit, 2),
        Command::new(
            "editor.duplicate-line",
            tr!("Duplicate Line"),
            edit::DuplicateLine,
        )
        .menu(Edit, 2),
    ];
    Commands::register(tr!("Edit"), commands, cx)?;
    let commands = [
        Command::new("editor.find", tr!("Find…"), format::Find).keys("cmd-f"),
        Command::new(
            "editor.find-and-replace",
            tr!("Find and Replace…"),
            format::FindAndReplace,
        )
        .keys("cmd-alt-f"),
        Command::new("editor.find-next", tr!("Find Next"), format::FindNext).keys("cmd-g"),
        Command::new(
            "editor.find-previous",
            tr!("Find Previous"),
            format::FindPrevious,
        )
        .keys("cmd-shift-g"),
        Command::new(
            "editor.use-selection-for-find",
            tr!("Use Selection for Find"),
            format::UseSelectionForFind,
        )
        .keys("cmd-alt-e"),
    ];
    let commands = commands.map(|command| {
        let command = command.scope(KeyScope::Note);
        command.menu(Edit, 2).submenu(tr!("Find"))
    });
    Commands::register(tr!("Find"), commands, cx)?;
    let commands = [
        Command::new("format.bold", tr!("Bold"), format::ToggleStrong)
            .keys("cmd-b")
            .menu(Format, 0),
        Command::new("format.italic", tr!("Italic"), format::ToggleEmphasis)
            .keys("cmd-i")
            .menu(Format, 0),
        Command::new(
            "format.strikethrough",
            tr!("Strikethrough"),
            format::ToggleStrikethrough,
        )
        .keys("cmd-shift-x")
        .menu(Format, 0),
        Command::new(
            "format.highlight",
            tr!("Highlight"),
            format::ToggleHighlight,
        )
        .keys("cmd-shift-h")
        .menu(Format, 0),
        Command::new("format.inline-code", tr!("Inline Code"), format::ToggleCode)
            .keys("cmd-shift-c")
            .menu(Format, 0),
        Command::new("format.link", tr!("Insert Link"), format::ToggleLink)
            .keys("cmd-k")
            .menu(Format, 0),
        Command::new(
            "format.inline-math",
            tr!("Inline Formula"),
            format::ToggleMath,
        )
        .menu(Format, 0),
        Command::new("format.heading-1", tr!("Heading 1"), format::ToggleHeading1)
            .keys("cmd-alt-1")
            .menu(Format, 1),
        Command::new("format.heading-2", tr!("Heading 2"), format::ToggleHeading2)
            .keys("cmd-alt-2")
            .menu(Format, 1),
        Command::new("format.heading-3", tr!("Heading 3"), format::ToggleHeading3)
            .keys("cmd-alt-3")
            .menu(Format, 1),
        Command::new("format.heading-4", tr!("Heading 4"), format::ToggleHeading4)
            .keys("cmd-alt-4")
            .menu(Format, 1),
        Command::new("format.heading-5", tr!("Heading 5"), format::ToggleHeading5)
            .keys("cmd-alt-5")
            .menu(Format, 1),
        Command::new("format.heading-6", tr!("Heading 6"), format::ToggleHeading6)
            .keys("cmd-alt-6")
            .menu(Format, 1),
        Command::new(
            "editor.turn-into-text",
            tr!("Turn into Text"),
            format::TurnIntoText,
        )
        .menu(Format, 1),
        Command::new(
            "format.unordered-list",
            tr!("Bulleted List"),
            format::ToggleBulletedList,
        )
        .menu(Format, 2),
        Command::new(
            "format.ordered-list",
            tr!("Numbered List"),
            format::ToggleNumberedList,
        )
        .menu(Format, 2),
        Command::new("format.task", tr!("Task"), format::ToggleTask)
            .keys("cmd-shift-l")
            .menu(Format, 2),
        Command::new(
            "format.task-list",
            tr!("Task List / Toggle Done"),
            format::ToggleTaskDone,
        )
        .keys("cmd-l")
        .menu(Format, 2),
        Command::new("format.blockquote", tr!("Quote"), format::ToggleQuote).menu(Format, 2),
        Command::new(
            "format.code-block",
            tr!("Code Block"),
            format::InsertCodeBlock,
        )
        .menu(Format, 3)
        .submenu(tr!("Insert")),
        Command::new(
            "format.math-block",
            tr!("Formula Block"),
            format::InsertMathBlock,
        )
        .menu(Format, 3)
        .submenu(tr!("Insert")),
        Command::new("format.callout", tr!("Callout"), format::InsertCallout)
            .menu(Format, 3)
            .submenu(tr!("Insert")),
        Command::new("format.table", tr!("Table"), format::InsertTable)
            .keys("cmd-shift-y")
            .menu(Format, 3)
            .submenu(tr!("Insert")),
        Command::new("format.image", tr!("Image"), format::InsertImage)
            .keys("cmd-shift-k")
            .menu(Format, 3)
            .submenu(tr!("Insert")),
        Command::new(
            "table.add-row-above",
            tr!("Add Row Above"),
            format::AddTableRowAbove,
        )
        .menu(Format, 4)
        .submenu(tr!("Table")),
        Command::new(
            "table.add-row-below",
            tr!("Add Row Below"),
            format::AddTableRowBelow,
        )
        .menu(Format, 4)
        .submenu(tr!("Table")),
        Command::new(
            "table.add-row-end",
            tr!("Add Row at End"),
            format::AddTableRowAtEnd,
        )
        .menu(Format, 4)
        .submenu(tr!("Table")),
        Command::new(
            "table.add-column-left",
            tr!("Add Column Left"),
            format::AddTableColumnLeft,
        )
        .menu(Format, 4)
        .submenu(tr!("Table")),
        Command::new(
            "table.add-column-right",
            tr!("Add Column Right"),
            format::AddTableColumnRight,
        )
        .menu(Format, 4)
        .submenu(tr!("Table")),
        Command::new(
            "table.add-column-end",
            tr!("Add Column at End"),
            format::AddTableColumnAtEnd,
        )
        .menu(Format, 4)
        .submenu(tr!("Table")),
        Command::new(
            "table.duplicate-row",
            tr!("Duplicate Row"),
            format::DuplicateTableRow,
        )
        .menu(Format, 4)
        .submenu(tr!("Table")),
        Command::new(
            "table.duplicate-column",
            tr!("Duplicate Column"),
            format::DuplicateTableColumn,
        )
        .menu(Format, 4)
        .submenu(tr!("Table")),
        Command::new(
            "table.move-row-up",
            tr!("Move Row Up"),
            format::MoveTableRowUp,
        )
        .menu(Format, 4)
        .submenu(tr!("Table")),
        Command::new(
            "table.move-row-down",
            tr!("Move Row Down"),
            format::MoveTableRowDown,
        )
        .menu(Format, 4)
        .submenu(tr!("Table")),
        Command::new(
            "table.move-column-left",
            tr!("Move Column Left"),
            format::MoveTableColumnLeft,
        )
        .menu(Format, 4)
        .submenu(tr!("Table")),
        Command::new(
            "table.move-column-right",
            tr!("Move Column Right"),
            format::MoveTableColumnRight,
        )
        .menu(Format, 4)
        .submenu(tr!("Table")),
        Command::new(
            "table.align-left",
            tr!("Align Column Left"),
            format::AlignTableColumnLeft,
        )
        .menu(Format, 4)
        .submenu(tr!("Table")),
        Command::new(
            "table.align-center",
            tr!("Align Column Center"),
            format::AlignTableColumnCenter,
        )
        .menu(Format, 4)
        .submenu(tr!("Table")),
        Command::new(
            "table.align-right",
            tr!("Align Column Right"),
            format::AlignTableColumnRight,
        )
        .menu(Format, 4)
        .submenu(tr!("Table")),
        Command::new("table.copy-row", tr!("Copy Row"), format::CopyTableRow)
            .menu(Format, 4)
            .submenu(tr!("Table")),
        Command::new(
            "table.copy-column",
            tr!("Copy Column"),
            format::CopyTableColumn,
        )
        .menu(Format, 4)
        .submenu(tr!("Table")),
        Command::new("table.copy", tr!("Copy Table"), format::CopyTable)
            .menu(Format, 4)
            .submenu(tr!("Table")),
        Command::new(
            "table.copy-markdown",
            tr!("Copy Table as Markdown"),
            format::CopyTableAsMarkdown,
        )
        .menu(Format, 4)
        .submenu(tr!("Table")),
        Command::new(
            "table.clear-cell",
            tr!("Clear Cell"),
            format::ClearTableCell,
        )
        .menu(Format, 4)
        .submenu(tr!("Table")),
        Command::new(
            "table.delete-row",
            tr!("Delete Row"),
            format::DeleteTableRow,
        )
        .menu(Format, 4)
        .submenu(tr!("Table")),
        Command::new(
            "table.delete-column",
            tr!("Delete Column"),
            format::DeleteTableColumn,
        )
        .menu(Format, 4)
        .submenu(tr!("Table")),
        Command::new("table.delete", tr!("Delete Table"), format::DeleteTable)
            .menu(Format, 4)
            .submenu(tr!("Table")),
        Command::new("editor.indent", tr!("Indent"), InsertTab)
            .keys("tab")
            .menu(Format, 4),
        Command::new("editor.outdent", tr!("Outdent"), format::Outdent)
            .keys("shift-tab")
            .menu(Format, 4),
        Command::new(
            "editor.insert-line-break",
            tr!("Insert Line Break"),
            format::InsertLineBreak,
        )
        .keys("shift-enter"),
        Command::new("editor.toggle-fold", tr!("Toggle Fold"), format::ToggleFold)
            .keys("cmd-alt-[")
            .menu(Format, 5)
            .submenu(tr!("Folding")),
        Command::new("editor.unfold-current", tr!("Unfold"), format::Unfold)
            .keys("cmd-alt-]")
            .menu(Format, 5)
            .submenu(tr!("Folding")),
        Command::new("editor.fold-all", tr!("Fold All"), format::FoldAll)
            .menu(Format, 5)
            .submenu(tr!("Folding")),
        Command::new("editor.unfold-all", tr!("Unfold All"), format::UnfoldAll)
            .menu(Format, 5)
            .submenu(tr!("Folding")),
    ];
    let commands = commands.map(|command| command.scope(KeyScope::Editor));
    Commands::register(tr!("Format"), commands, cx)?;
    let commands = [
        Command::new("window.close", tr!("Close Window"), CloseWindow)
            .keys("cmd-shift-w")
            .menu(File, 3),
        Command::new("window.minimize", tr!("Minimize"), MinimizeWindow)
            .keys("cmd-m")
            .menu(Window, 0),
        Command::new("window.zoom", tr!("Zoom"), ZoomWindow).menu(Window, 0),
        Command::new(
            "window.toggle-full-screen",
            tr!("Toggle Full Screen"),
            ToggleFullScreen,
        )
        .keys(if cx.platform_info().is_mac() {
            "cmd-ctrl-f"
        } else {
            "f11"
        })
        .menu(View, 5),
        Command::new("app.settings", tr!("Settings…"), OpenSettings)
            .keys("cmd-,")
            .icon(IconName::Settings),
        Command::new("app.quit", tr!("Quit Pitaya"), Quit).keys("cmd-q"),
    ];
    Commands::register(tr!("App"), commands, cx)?;
    let commands = [
        Command::new("help.open-docs", tr!("Pitaya Help"), OpenHelp).menu(Help, 0),
        Command::new(
            "help.keyboard-shortcuts",
            tr!("Keyboard Shortcuts"),
            ShowShortcuts,
        )
        .menu(Help, 0),
    ];
    Commands::register(tr!("Help"), commands, cx)?;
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
    workspace.open_modal(ModalKind::Command, tr!("Change Icon"), picker, window, cx);
}
