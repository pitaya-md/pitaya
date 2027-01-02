use gpui::{
    App, AppContext, Context, DismissEvent, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, Render, TestAppContext, Window, div,
};
use pretty_assertions::assert_eq;
use ui::ModalKind;
use workspace::{
    Commands, NoteMatch, TextRow, VaultSearch,
    actions::{
        CloseVault, FilterSearch, OpenCommandPalette, OpenQuickSwitcher, SearchVault, SwitchVault,
    },
};

use crate::support::{TestWindow, text};

const NOTES: &[(&str, &str)] = &[
    (
        "Recipes/Apple pie.md",
        "---\ntags: [food]\n---\nBake the crust first.",
    ),
    ("Recipes/Bread.md", "Flour, water and salt."),
    ("Journal.md", "Today I baked an apple pie."),
];

struct Question(FocusHandle);

impl EventEmitter<DismissEvent> for Question {}

impl Focusable for Question {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.0.clone()
    }
}

impl Render for Question {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().track_focus(&self.0)
    }
}

#[gpui::test]
fn the_switcher_finds_a_note_by_a_part_of_its_name(cx: &mut TestAppContext) {
    let window = TestWindow::new(NOTES, cx);
    let switcher = window.update(cx, |workspace, window, cx| {
        workspace.open_quick_switcher(window, cx)
    });
    window.typed("brea", cx);
    switcher.read_with(cx, |switcher, _| {
        let NoteMatch::Note { title, folder, .. } = &switcher.matches()[0] else {
            panic!("the note exists");
        };
        assert_eq!(title.as_slice(), std::slice::from_ref(&(0..4)));
        assert!(folder.is_empty());
        let preview = switcher.delegate().note_preview().unwrap();
        assert_eq!(preview.paragraphs(), ["Flour, water and salt."]);
    });
    window.keys("enter", cx);
    assert_eq!(window.tabs(cx), [["Recipes/Bread.md*"]]);
    window.typed("Mix ", cx);
    assert_eq!(text(&window.document(cx), cx), "Mix Flour, water and salt.");
}

#[gpui::test]
fn the_palette_runs_a_command_where_the_focus_was(cx: &mut TestAppContext) {
    let window = TestWindow::new(NOTES, cx);
    window.open_note("Journal.md", cx);
    window.act(OpenCommandPalette, cx);
    window.typed("split right", cx);
    window.keys("enter", cx);
    assert_eq!(window.tabs(cx), [["Journal.md*"], ["Journal.md*"]]);
    let recent = window.update(cx, |workspace, _, _| workspace.recent_commands().to_vec());
    assert_eq!(recent, ["file.open-in-right-split".into()]);
}

#[gpui::test]
fn only_one_list_is_open_and_dialogs_keep_their_place(cx: &mut TestAppContext) {
    let window = TestWindow::new(NOTES, cx);
    window.open_note("Journal.md", cx);
    window.act(OpenQuickSwitcher, cx);
    window.act(OpenCommandPalette, cx);
    window.act(SwitchVault, cx);
    let new_tab = cx.read(|cx| {
        Commands::get("tabs.new", cx)
            .unwrap()
            .action()
            .boxed_clone()
    });
    let open_new_tab = |cx: &mut TestAppContext| {
        window.update(cx, |_, window, cx| {
            window.dispatch_action(new_tab.boxed_clone(), cx);
        });
        cx.run_until_parked();
    };
    open_new_tab(cx);
    window.act(OpenQuickSwitcher, cx);
    window.typed("One. ", cx);
    assert!(text(&window.document(cx), cx).starts_with("One. Today"));

    let dialog = window.update(cx, |workspace, window, cx| {
        let dialog = cx.new(|cx| Question(cx.focus_handle()));
        workspace.open_modal(ModalKind::Dialog, "Question", dialog.clone(), window, cx);
        dialog
    });
    window.act(OpenQuickSwitcher, cx);
    window.act(OpenCommandPalette, cx);
    open_new_tab(cx);
    window.update(cx, |_, window, cx| {
        assert!(dialog.focus_handle(cx).is_focused(window));
    });
    window.keys("escape", cx);
    window.typed("Two. ", cx);
    assert!(text(&window.document(cx), cx).starts_with("One. Two. Today"));
}

#[gpui::test]
fn the_search_leads_to_the_place_in_the_text(cx: &mut TestAppContext) {
    let window = TestWindow::new(NOTES, cx);
    let search = window.update(cx, |workspace, window, cx| {
        workspace.show_panel(VaultSearch::ID, window, cx);
        workspace.panel::<VaultSearch>().unwrap()
    });
    search.update(cx, |search, cx| search.set_query("crust", cx));
    cx.run_until_parked();
    search.read_with(cx, |search, _| {
        let [TextRow::Note { note, .. }, TextRow::Place { index: 0, .. }] = search.matches() else {
            panic!("one note has the word once");
        };
        assert_eq!(note.path.as_str(), "Recipes/Apple pie.md");
        let snippet = &note.places[0].snippet;
        assert_eq!(&snippet.text[snippet.highlights[0].clone()], "crust");
    });
    window.keys("enter", cx);
    window.typed("dough", cx);
    assert!(text(&window.document(cx), cx).ends_with("Bake the dough first."));

    window.act(SearchVault, cx);
    window.typed("nothing", cx);
    window.keys("escape", cx);
    window.typed("!", cx);
    assert!(text(&window.document(cx), cx).ends_with("Bake the dough! first."));
}

#[gpui::test]
fn the_menu_of_the_search_filters_and_sorts(cx: &mut TestAppContext) {
    let window = TestWindow::new(NOTES, cx);
    let search = window.update(cx, |workspace, window, cx| {
        workspace.show_panel(VaultSearch::ID, window, cx);
        workspace.panel::<VaultSearch>().unwrap()
    });
    window.typed("baked", cx);
    let found = |cx: &TestAppContext| {
        search.read_with(cx, |search, _| {
            let rows = search.matches().iter();
            let paths = rows.filter_map(|row| match row {
                TextRow::Note { note, .. } => Some(note.path.as_str().to_owned()),
                _ => None,
            });
            paths.collect::<Vec<_>>()
        })
    };
    let choose = |steps: usize, cx: &mut TestAppContext| {
        window.act(FilterSearch, cx);
        window.keys(&"down ".repeat(steps), cx);
        window.keys("enter", cx);
    };
    choose(2, cx);
    let query = |cx: &TestAppContext| search.read_with(cx, |search, cx| search.query(cx));
    assert_eq!(query(cx), "baked tag:");
    assert_eq!(found(cx), ["Journal.md", "Recipes/Apple pie.md"]);
    window.typed("food", cx);
    assert_eq!(query(cx), "baked tag:food");
    assert_eq!(found(cx), ["Recipes/Apple pie.md"]);

    search.update(cx, |search, cx| search.set_query("path:recipes", cx));
    choose(6, cx);
    assert_eq!(found(cx), ["Recipes/Apple pie.md", "Recipes/Bread.md"]);
    assert_eq!(query(cx), "path:recipes");
}

#[gpui::test]
fn a_closed_vault_is_saved_and_can_open_in_the_same_window(cx: &mut TestAppContext) {
    let window = TestWindow::new(NOTES, cx);
    window.open_note("Journal.md", cx);
    window.typed("Yes. ", cx);
    window.act(CloseVault, cx);
    let is_open = window
        .shell
        .read_with(cx, |shell, _| shell.workspace().is_some());
    assert!(!is_open.unwrap());
    let saved = "Yes. Today I baked an apple pie.";
    assert_eq!(window.on_disk("Journal.md").unwrap(), saved);

    let root = window.folder.path().canonicalize().unwrap();
    let opened = window
        .shell
        .update(cx, |shell, window, cx| shell.open(root, window, cx));
    opened.unwrap();
    cx.run_until_parked();
    assert_eq!(window.tabs(cx), [["Journal.md*"]]);
}

#[gpui::test]
fn a_vault_with_its_own_window_never_leaves_another_window_empty(cx: &mut TestAppContext) {
    let window = TestWindow::new(NOTES, cx);
    let folder = tempfile::tempdir().unwrap();
    let other = TestWindow::open(folder.path(), cx);
    let switch = |cx: &mut TestAppContext| {
        window.act(SwitchVault, cx);
        window.keys("secondary-enter", cx);
    };
    let vault = |cx: &TestAppContext| {
        let workspace = window.workspace(cx);
        workspace.read_with(cx, |workspace, cx| {
            workspace.vault().read(cx).vault().location().to_owned()
        })
    };

    switch(cx);
    assert_eq!(vault(cx), window.folder.path().canonicalize().unwrap());
    assert_eq!(cx.windows().len(), 2);

    cx.dispatch_action(other.into(), CloseVault);
    cx.run_until_parked();
    switch(cx);
    assert_eq!(vault(cx), folder.path().canonicalize().unwrap());
}
