# Architecture

Pitaya is a local-first Markdown workspace. The desktop app is Rust and GPUI. The mobile app is
React Native. The same plugin and theme files run on both.

## Repository

```text
crates/     Rust: the desktop app and everything it is built from
packages/   public plugin API and what runs beside plugins
apps/       mobile (Expo)
```

Crates are named as Zed names them: short, snake_case, no product prefix, with `src/<crate>.rs` as
the library root. The binary crate is `pitaya`.

| Crate | Owns | Depends on |
| --- | --- | --- |
| `css` | CSS parsing, cascade, `var()`, `color-mix()`, selector matching over a caller-supplied tree | |
| `theme` | typed tokens, community theme manifests, unsupported-rule report | `css`, `icons` |
| `markdown` | blocks, inline spans, frontmatter, links, tags, tasks | |
| `html_markdown` | reads a web page and writes it as Markdown | |
| `emoji` | the list of all emoji, with names and search, which `generate.ts` writes from the data of Unicode | none |
| `properties` | typed properties, the vault schema, databases | `emoji`, `markdown` |
| `updates` | new versions of the app: the signed manifest, channels, the download, and the way into the place of the version that runs | `settings` |
| `updates_ui` | the updates on the General page of the settings, the item in the status bar while something happens, the tab with what is new after an update, and the command that looks for a version | GPUI, `markdown_ui`, `settings_ui`, `updates`, `workspace` |
| `vault` | the open vault, `VaultPath`, notes, file index, events. `open_once` looks at a vault without following the disk. `OutsideFile` is a text file of no vault, which is saved where it is | `file_lock` |
| `language` | the language in use, the texts of the app in each language, dates and numbers. No file is read at run time | `language_macros` |
| `language_macros` | `tr!`, which finds the translation of a text while the app compiles | none |
| `comments` | comment threads on parts of a note: anchors, mentions, files | `vault` |
| `collab` | one note that several people edit at once: the shared text, who is there, and the protocol between them, without network or threads | `merge`, `sync` |
| `agent_tools` | what an agent can do in a vault: the tools, their schemas and whether they read, write memories or only suggest. It knows no protocol and no model | `memory`, `vault` |
| `agent` | one conversation with Pip: asks the model, runs its tools, stops at once, and keeps conversations on this device. No screen and no network | `agent_tools`, `language_model`, `memory`, `vault` |
| `agent_setup` | adds Pitaya to the settings of the agents on this computer and takes it out again, with a plan that the person sees first. It knows nothing of vaults | none |
| `secrets` | text that must not be seen, and the keychain of the system, with the names of what Pitaya keeps there | none |
| `language_model` | what Pitaya asks of a language model, whoever runs it: requests, tools, the answer in pieces, errors that a person can act on. It knows no network, account or vault | none |
| `language_models` | the providers, one file for each, and the credential that a provider asks for before each request: a key, or the ChatGPT account of the person. OpenAI and Anthropic | `language_model`, `secrets` |
| `mcp_server` | the Model Context Protocol over standard input and output, for agents of other programs | `agent_tools`, `memory` |
| `memory` | agent memory, off by default ([rules](agent-memory.md)) | `markdown`, `merge`, `search`, `vault` |
| `search` | fuzzy matching, the full text index, highlights, and filters that say which files to keep | `markdown` |
| `notes_index` | links, tags, tasks, headings and bookmarks of a vault, and the links of its canvases, completion, renaming without breaking links. A rename replaces single texts of a canvas and keeps the rest byte for byte | `json_canvas`, `markdown`, `properties`, `search`, `vault` |
| `graph` | the notes of a vault and their links as a graph: what it has, what filters leave, what is near one note, and the forces that place each note. It knows no screen | `notes_index`, `properties`, `search`, `vault` |
| `graph_ui` | the tabs with the graph of the whole vault and of one note: their options, mouse, keyboard and drawing. A person who cannot open everything of a vault never sees the names of missing files there | `graph`, `live_index`, `sync_ui`, `tags_ui`, `workspace` |
| `templates` | note templates with values, daily notes | `markdown`, `properties`, `vault` |
| `settings` | typed settings of the vault and of this device, their files, hotkeys, the list of fields | `markdown`, `vault` |
| `theme_settings` | a theme with the options, accent, fonts and sizes that a person chose, for every app | `css`, `settings`, `theme` |
| `settings_ui` | the settings window, and what applies settings to the running app: theme and hotkeys | GPUI, `css`, `font_files`, `icon_files`, `native_ui`, `picture_files`, `settings`, `theme`, `theme_settings`, `ui`, `vault` |
| `merge` | three-way merges of Markdown and of JSON settings, conflict markers | |
| `sync` | keys, encryption, sync planning, server payloads | |
| `sync_client` | the sync server over HTTP, the connection to the others in a note, accounts and their session | `secrets`, `sync` |
| `sync_engine` | the loop that keeps a vault and the server equal, its state and its log, and the role of the person when a process opens the vault without the app | `merge`, `sync`, `sync_client`, `vault` |
| `sync_test_server` | a server in memory with faults on demand, for tests only | `sync`, `sync_client` |
| `sync_ui` | the screens of the first page about an account, the account and the Sync pages of the settings, the vaults of the account and its invitations on the Vaults page, its state in the status bar, and the engine of each open vault | GPUI, `history_ui`, `onboarding`, `row_list`, `settings_ui`, `sync_client`, `sync_engine`, `workspace` |
| `sharing_ui` | who shares a vault: the People page of the settings, the access to a note or folder, notes on the web, and the templates for the team or for everyone | GPUI, `database_ui`, `export`, `live_index`, `plugin_ui`, `property_ui`, `settings_ui`, `sync_client`, `sync_ui`, `templates`, `templates_ui`, `workspace` |
| `teams_ui` | the Teams group of the settings: a page for each team with its vaults, people and settings, who opens each vault, invitations to a team, and the page to make or join one | GPUI, `settings_ui`, `sync_client`, `sync_ui`, `ui`, `workspace` |
| `sandbox` | lets a process keep what it has open and reach nothing else, on Linux so far | |
| `end_signals` | tells the app on Linux that the system wants it to end, so that it can save first | |
| `heap_limits` | makes the allocator of Linux give memory back that the app no longer uses | |
| `image_base` | where the running program begins in memory, so that an address in the error log fits the symbols of its release | |
| `file_lock` | locks on a file between processes and threads, also on the storage that Android apps share | |
| `large_stack` | runs one piece of work on a thread with room for functions that call themselves many times, such as those that read diagrams and SVG | |
| `thread_clock` | the processor time that another thread has used | |
| `plugin_host` | Hermes, plugin DOM, Pitaya and Obsidian APIs, permissions. Phones get their Hermes from `scripts/plugin-engine` | `css`, `plugin_manifest`, `thread_clock` |
| `plugin_manifest` | what a plugin says about itself: its manifest, its id, and its permissions with their words | none |
| `dom_view` | draws the DOM of a plugin: boxes, text, tables, controls and events, and the page that plugins expect | GPUI, `css`, `editor`, `plugin_host`, `theme`, `ui` |
| `plugin_looks` | what plugins change in a note, for the desktop and the phone: other texts, classes, callouts, folds and types of properties | `css`, `export`, `markdown`, `plugin_host`, `properties`, `theme` |
| `plugin_notes` | what plugins read of a note: its metadata and its blocks as HTML | `markdown`, `plugin_host` |
| `plugin_vault` | an open vault as its plugins see it, for the desktop and the phone: files, notes and links, what is installed and turned on, storage, secrets and web requests | `notes_index`, `plugin_host`, `plugin_notes`, `secrets`, `vault` |
| `phone_plugins` | runs the plugins of the vault that is open on a phone: the `Host` of the phone, turning them on and off, one thread for what they write. The app implements its trait `App` | `notes_index`, `plugin_host`, `plugin_looks`, `plugin_vault`, `vault` |
| `plugin_ui` | runs the plugins of each open vault: the real `Host`, turning them on and off, blocks, tabs, panels and commands | GPUI, `dom_view`, `export`, `live_index`, `native_ui`, `plugin_host`, `plugin_looks`, `plugin_notes`, `plugin_vault`, `properties`, `property_ui`, `settings_ui`, `workspace` |
| `marketplace` | the list of plugins and themes that other people made: what is in it, what is blocked, and downloading, checking, installing, updating and removing | `css`, `font_files`, `icon_files`, `picture_files`, `plugin_manifest`, `theme`, `vault` |
| `marketplace_ui` | the Marketplace tab: finding, installing, updating and removing plugins and themes, and the templates that everyone can use | GPUI, `markdown_ui`, `marketplace`, `plugin_ui`, `settings_ui`, `sync_client`, `sync_ui`, `templates`, `templates_ui`, `workspace` |
| `text` | the text of a document: snapshots, changes, selections, undo history and search, for any app that edits notes | |
| `text_changes` | what changed from one text to the next, by lines and by words | |
| `editor` | the text editor of the desktop: a `text` buffer that tells its views about changes, input, text layout, decorations | GPUI, `text` |
| `mobile_core` | what the mobile app calls of the other crates, exported to Swift and Kotlin with UniFFI. It has no rules of its own | `comments`, `drawing`, `formula`, `markdown`, `marketplace`, `merge`, `note_style`, `note_text`, `notes_index`, `phone_plugins`, `plugin_host`, `plugin_looks`, `plugin_manifest`, `plugin_vault`, `properties`, `search`, `secrets`, `settings`, `sync`, `sync_client`, `system_fonts`, `tags`, `tasks`, `templates`, `text`, `text_changes`, `theme`, `theme_settings`, `vault` |
| `note_style` | how the parts of a note look under a theme, in plain colors and pixels: headings, callouts, code, lists, tables and inline marks | `css`, `markdown`, `theme` |
| `note_text` | what Markdown means while a note is edited, without a toolkit: editing commands, link targets, folds, conflicts, code colors, and the parts of a preview, for any app that edits notes | `markdown`, `note_style`, `text`, `theme` |
| `markdown_ui` | Markdown as interface: Live Preview for the editor, find and replace, the list of suggestions at the caret, and the blocks it shares with Reading View | GPUI, `date_picker`, `editor`, `markdown`, `note_style`, `note_text`, `theme`, `ui` |
| `vim` | Vim mode for one editor: motions, operators, registers, search and the line for typed commands | GPUI, `editor`, `ui` |
| `emoji_picker` | a popover in which the user picks an emoji | GPUI, `emoji`, `ui` |
| `native_ui` | what the system draws: window materials, menus, alerts, popovers, notifications, the color panel. It also asks the system which app opens Markdown files | GPUI, `icons` |
| `ui` | shared GPUI components styled from `theme` | GPUI, `editor`, `icons`, `native_ui`, `picture_files`, `theme` |
| `workspace` | windows, panes, tabs, sidebar, command palette, search, open notes and their saving. A Markdown file of no vault shows in a tab for now: nothing indexes, syncs or remembers it | GPUI, all of the above |
| `live_index` | the `notes_index` of each open vault, followed in the background, and its bookmarks. It also tells notes which links lead to nothing, and finds notes by name for pickers | GPUI, `markdown_ui`, `notes_index`, `search`, `vault`, `workspace` |
| `row_list` | a list with titles and rows for sidebars and pages, moved through with the keyboard | GPUI, `ui` |
| `note_sidebar` | backlinks and outline of the open note | GPUI, `live_index`, `markdown_ui`, `row_list`, `search`, `workspace` |
| `comments_ui` | the threads of the open note in the right sidebar, the marks of their text, and notifications of mentions and replies | GPUI, `comments`, `editor`, `markdown_ui`, `native_ui`, `sync_ui`, `workspace` |
| `collab_ui` | the open notes that several people edit at once: their text and cursors in the editor, and who is there in the status bar | GPUI, `collab`, `editor`, `history_ui`, `sync_client`, `sync_engine`, `sync_ui`, `ui`, `vault`, `workspace` |
| `note_edit` | changes to notes from outside their editor: one note, or many while they are held | GPUI, `markdown`, `notes_index`, `ui`, `workspace` |
| `note_suggestions` | what the list at the caret suggests: links, tags, people, commands | GPUI, `live_index`, `markdown_ui`, `notes_index`, `search`, `sync_ui`, `workspace` |
| `link_rename` | renames and moves that keep links right: question, progress, report, undo | GPUI, `live_index`, `note_edit`, `notes_index`, `row_list`, `workspace` |
| `bookmarks_ui` | the pinned notes in the left sidebar, and the command that pins one | GPUI, `live_index`, `notes_index`, `row_list`, `workspace` |
| `tags` | the colors of the tags of a vault, for the desktop and the phone | `properties`, `vault` |
| `tags_ui` | the tree of tags in the left sidebar, a page for the notes of a tag, the tag picker, colors, and renames in every note | GPUI, `live_index`, `markdown`, `note_edit`, `notes_index`, `row_list`, `tags`, `workspace` |
| `date_picker` | a month in which the user picks a day, and the weeks of a month | GPUI, `markdown`, `ui` |
| `picture_limits` | refuses a picture that would take too much memory: it reads the header, and counts the frames of an animation, before anything is decoded. An SVG that says it is huge is drawn smaller instead. The pictures of notes, of the vault files and the SVG that plugins show, of the Marketplace and of public notes go through it, and `open_vault` tells it to forget a file that changed. `thumbnails`, `drawing` and the PDF export have limits of their own | GPUI |
| `thumbnails` | small copies of the pictures in a vault: scaled in the background, two at a time, within a limit of bytes | GPUI |
| `tasks` | the tasks of a vault without a toolkit: their lists, what a typed text says, changes of their lines, and when to remind, for the desktop and the phone | `markdown`, `notes_index`, `settings`, `vault` |
| `tasks_ui` | a page for all tasks, with a button at the foot of the left sidebar that says what is due, the dialog that adds or changes a task, and reminders as notifications | GPUI, `date_picker`, `live_index`, `markdown`, `native_ui`, `note_edit`, `notes_index`, `row_list`, `settings`, `settings_ui`, `tasks`, `workspace` |
| `property_ui` | the values of properties and the controls that change them, the settings of a property, and the open vault's schema | GPUI, `date_picker`, `live_index`, `markdown_ui`, `note_edit`, `properties`, `tags_ui`, `ui`, `workspace` |
| `database_ui` | a tab with the notes of a folder as a database, and the commands that turn a folder into one and back | GPUI, `live_index`, `note_edit`, `properties`, `property_ui`, `templates`, `templates_ui`, `thumbnails`, `workspace` |
| `properties_panel` | the properties of a note in a card above its text, and the picker that adds one | GPUI, `editor`, `live_index`, `properties`, `property_ui`, `workspace` |
| `templates_ui` | notes from templates, daily notes, and the page that manages templates | GPUI, `live_index`, `markdown_ui`, `properties`, `property_ui`, `row_list`, `settings_ui`, `templates`, `workspace` |
| `pdf` | reads PDF files in a process of their own: pages as pictures, text, links, outline | `hayro`, `sandbox` |
| `pdf_ui` | PDF files in a tab, and their pages in notes | GPUI, `editor`, `markdown_ui`, `pdf`, `row_list`, `workspace` |
| `image_viewer` | the pictures of the vault in tabs, with zoom | GPUI, `markdown`, `picture_limits`, `workspace` |
| `json_canvas` | reads `.canvas` files (JSON Canvas 1.0), says where their arrows go and where in the file each card has its texts, and gives the edits of a change, which touch nothing else in the file. What it does not know it leaves out, and one card with an error does not lose the others | |
| `canvas_ui` | a canvas in a tab, which shows its cards, groups and arrows. What the person moves, writes, colors, groups, adds or deletes goes into the text of its `Document` as the smallest edits, and undo is the one of that text. It lays out only what is in view, and the text of a few cards in each frame. Links to the web are never loaded | GPUI, `editor`, `json_canvas`, `live_index`, `markdown_ui`, `notes_index`, `tags`, `thumbnails`, `workspace` |
| `system_fonts` | the fonts of the device, read once, for the SVG that is drawn without GPUI | |
| `drawing` | reads and changes the drawings that notes keep in code blocks, and turns them into SVG | `large_stack`, `system_fonts` |
| `mermaid` | turns Mermaid diagrams into SVG in the colors of the app, and tells where their links are | `formula`, `large_stack`, `merman`, `usvg` |
| `diagram_ui` | drawings and Mermaid diagrams in notes, in place of their code blocks, the window that shows a diagram large, and the board that changes a drawing | GPUI, `drawing`, `editor`, `large_stack`, `markdown`, `markdown_ui`, `mermaid`, `workspace` |
| `formula_ui` | drawn formulas in notes, in place of their source until the caret goes there. Each is laid out once per note and painted once per size and color | GPUI, `editor`, `formula`, `markdown`, `workspace` |
| `history_ui` | earlier versions of a note, here and on the server, and the deleted notes: a look into them, comparing, restoring, deleting for good | GPUI, `editor`, `markdown_ui`, `note_edit`, `row_list`, `text_changes`, `vault`, `workspace` |
| `agent_ui` | the AI page of the settings, with what each agent may do and the dialog that connects it, the Memory tab with what agents suggest and remember, and how much waits in the status bar. It decides nothing about access: `memory` does | GPUI, `agent_setup`, `history_ui`, `markdown_ui`, `memory`, `property_ui`, `settings_ui`, `sync_ui`, `vault`, `workspace` |
| `pip_ui` | Pip in the right sidebar: the account that answers, the conversations of each vault, and the panel | GPUI, `agent`, `agent_ui`, `language_model`, `language_models`, `live_index`, `markdown_ui`, `memory`, `notes_index`, `secrets`, `workspace` |
| `font_files` | checks the fonts that themes bring, unpacks WOFF and WOFF2, takes single weights out of a font with many, and gives each font a name of its own | `ttf-parser`, `wuff` |
| `icon_files` | checks the icons that themes bring, and writes each again as an SVG with only its shapes | `usvg` |
| `icons` | the one set of icons that the app, plugins and themes draw from, and the names of Lucide for them | |
| `picture_files` | checks the background pictures that themes bring, before anything decodes them | `image`, `usvg` |
| `formula` | turns TeX formulas into shapes and SVG, with the fonts of KaTeX | `css`, `large_stack`, `ratex-*`, `ttf-parser` |
| `export` | a note as a cleaned page, as HTML that stands alone and as PDF with real text, tables and database views as CSV | `css`, `drawing`, `formula`, `krilla`, `large_stack`, `markdown`, `mermaid`, `parley`, `properties`, `system_fonts`, `theme` |
| `import` | what every import from another app needs: files that arrive a few at a time and whole, its progress, what was different or stayed out, the record that keeps a second import from bringing the same, the report, and properties of the vault for the columns of databases | `notes_index`, `properties`, `vault` |
| `obsidian` | the integration with the files of Obsidian, a separate app: reads its vault, brings it into a folder of the open vault with the links of its notes and canvases right, converts its themes, copies its plugins, and says which of its settings have a counterpart | `css`, `font_files`, `icon_files`, `icons`, `import`, `markdown`, `notes_index`, `picture_files`, `theme`, `vault` |
| `notion` | the integration with the files of Notion, a separate app: reads the archive of an export, as HTML or as Markdown and CSV, or what `notion_client` brought from an account, turns the pages into notes of a folder with their files and links and the databases into databases with their views, and says what is different here | `html5ever`, `import`, `markdown`, `notes_index`, `notion_client`, `properties`, `vault`, `zip` |
| `evernote` | the integration with the files of Evernote, a separate app: goes through each `.enex` once, remembers only the heads of its notes, and turns each note into one of a folder with its files, tasks, tags and links | `html_markdown`, `import`, `markdown`, `vault` |
| `logseq` | the integration with the files of Logseq, a separate app: reads the folder of a graph and turns each page into a note that is still a list, with its references to blocks, tasks, properties and files in the way of Pitaya | `html_markdown`, `import`, `markdown`, `notes_index`, `vault` |
| `bear` | the integration with the backups of Bear, a separate app: reads the archive with a folder for each note, and turns what only Bear writes, such as tags with spaces, into what Pitaya has for it | `import`, `markdown`, `notes_index`, `vault` |
| `notion_client` | reads the pages of a Notion account over its API into a folder among the data of the app: the limits of Notion, files, and going on after a stop. Only requests to `api.notion.com` have the key. The keychain has it under `services::IMPORT`, for exactly as long as the folder is there. It makes no notes | `file_lock`, `secrets` |
| `exchange_ui` | the commands that export the open note, and the imports from other apps. `apps` lists the apps, with the icon of each as its maker draws it. `import_dialog` asks for the folder when an app needs nothing else, and the others have a dialog of their own. A dialog only asks: `job` runs the import while the person goes on working, and `status` shows it in the status bar | GPUI, `bear`, `database_ui`, `evernote`, `export`, `graph_ui`, `import`, `live_index`, `logseq`, `note_edit`, `notion`, `notion_client`, `obsidian`, `plugin_ui`, `property_ui`, `search`, `secrets`, `settings_ui`, `sync_ui`, `theme`, `workspace` |
| `only_app` | one running app for each data folder, on Linux and Windows: a lock, and a way to hand over what another start was asked to open | |
| `onboarding` | the screens of a window without a vault: the vaults of the last times, the way to a new one or to an existing folder, what shows of it, light or dark, and the first note. It has the place and the pieces for the screens about an account, which `sync_ui` draws | GPUI, `settings`, `settings_ui`, `vault`, `workspace` |
| `word_count` | words and characters of the note or the selection in the status bar | GPUI, `editor`, `markdown`, `search`, `workspace` |
| `app_benchmarks` | measures the memory and the speed of the app on generated vaults, by hand ([how](performance.md)) | `pitaya`, `sync_test_server` |
| `test_window` | a window on a temporary vault, only for tests | GPUI, `ui`, `vault`, `workspace` |
| `pitaya` | the app: command line, startup, menu bar, packaging, and the hidden start that measures it | GPUI, `workspace` |

Only crates marked GPUI may depend on `gpui`. `deny.toml` enforces it.

## Rules

- One owner per piece of state. All note writes go through `vault`, including plugin and sync writes.
- Paths inside a vault are `VaultPath`. A raw string becomes one only by parsing.
- Blocking work never runs on the GPUI main thread. Plugin code runs on its own thread.
- The UI reads immutable snapshots. It never waits on a lock held during I/O or JavaScript.
- `editor` knows nothing about Markdown or plugins. It renders decorations others give it.
- Unsupported plugin APIs and CSS are reported by name. They never fail silently.

## Workspace state

```text
App            recent vaults, window bounds          state.json in the app's data folder
               text of vaults whose folder is gone   unsaved/<vault id>/ in the same folder
  Commands     id, action, keys, place in menus      one registry for every surface
  Shell        root view of a window                 start page, opening, or a workspace
    Workspace  split tree, active pane, sidebar      .pitaya/workspace.json
      OpenVault    vault, snapshot, VaultConfig      the only receiver of VaultEvent
        Document   buffer, version on disk, status   the only caller of Vault::edit
        SearchIndex                                  owned by one background task
      Pane         tabs and the active one
        Item       what a tab shows, such as a NoteView on a document's buffer
      Panel        a view in a sidebar, such as the file tree
      StatusItem   a part of the status bar
```

A window shows one vault, and a vault is open in one window. Tabs of the same note share one
`Document`, so they share the text and its undo history.

### Extension points

A feature crate or a plugin adds to the app without a change in `workspace`. Each of these registries
holds values with a factory, under an id that never changes:

| Registry | Holds | Implement |
| --- | --- | --- |
| `ItemKinds` | kinds of tabs, and which files they open | `Item` |
| `PanelKinds` | views of the left or right sidebar | `Panel` |
| `SidebarLinks` | buttons beside the name of the vault that open a tab, such as Tasks | nothing |
| `StatusItemKinds` | parts of the status bar | `StatusItem` |
| `NoteExtensions` | what draws in the notes that show, in a decoration layer of its own, or suggests text in them | nothing, or `SuggestionSource` |
| `FileMenuExtensions` | items for the context menu of files and folders that depend on the file | a task with the items |
| `Commands` | actions with keys and places in menus | nothing, or a GPUI action |

`StartPage` is not a registry: one crate, `onboarding`, says what a window without a vault shows. It
leads to the settings of sync and of Obsidian by the ids of their commands, and leaves out what has
no command. `sync_ui` hands it the screens about an account with `onboarding::Accounts`. A server
must say in its capabilities that people sign in on a page of its own. A link with an invitation goes to a window that
still shows its first screen, or else to the settings.

- Entries come and go while the app runs, and every window follows. One Rust type can stand behind
  many ids, as plugins need it.
- A tab is a `Location`: the id of its kind, a path, and a state in JSON. The session file, the
  history and closed tabs hold only that.
- When a kind goes away, its tabs say so and keep their state. They open again when it is back.
- A factory runs while the workspace is being updated, so it cannot read the workspace.
- A `NoteEditor` holds its suggestion sources weakly. The state that an extension keeps for a note holds
  them, so they go away together.
- An item that is there at once must be a ready task. It then has the focus before the next key.

### Pickers

`Picker` is the field with a list below it that the palette, the quick switcher, the search and the
vault switcher share. A `PickerDelegate` finds the rows. `cmd-enter` chooses a row in the other way that
the delegate has: in a pane beside, or in the same window for a vault. The search keeps the last
queries in `searchHistory` of `.pitaya/local.json`.

The quick switcher shows the start of the selected note next to the rows, or the text around the place
that it found. A narrow window leaves the preview out.

### Folders and files on the command line

`pitaya <folder>` opens a vault, and `pitaya <file>` shows a file in the nearest vault above it, in the
window that the vault has already. `open_from_outside` does both, also for what `only_app` hands over.
A file that is in no vault leads to a question, because to open a folder as a vault writes into it. A
path that does not exist leads to a message and makes nothing, and a file that Pitaya cannot show goes
to no other program.

### Links that open the app

`pitaya://<kind>/…` opens the app from an email or a website. macOS gives the address to the app,
and elsewhere it is an argument of the command line. On Linux and Windows an app that starts while
another one uses the same data folder hands its arguments over with `only_app`, and ends.
`open_app_link` finds the kind in `AppLinkKinds`, where each feature registers its own:
`invite`, `sign-in`, `sync` and `billing` in `sync_ui`, `team-invite` in
`teams_ui`, `s` in `sharing_ui`, and `marketplace` in `marketplace_ui`. A link
that comes before the first window waits for it. The apps of `scripts/bundle-mac.sh` and
`scripts/bundle-fedora.sh` take `pitaya-preview://` instead, so that they get no links of an installed
Pitaya. Only the package of a
release may declare `pitaya`.

Anyone can make such a link, so it only shows something. It never writes a note, installs an
extension or chooses a server without asking. `sign-in` counts only for a sign-in of this app that
still waits and whose state it has. A link to set a new password that names another server waits on the sync
page until the person chooses that server there. One that comes while the form has text waits too.
`pitaya://invite/{token}?server={address}#k={key}` shows an invitation on the Vaults page, like the
`https` link that a person pastes there. A server where nobody is known to be signed in is named first
and asked only when the person goes on, and only the person accepts. The key after the `#` goes to no
server. An account whose keys are locked cannot accept a link, because that would use the invitation up
without keeping its key.
`pitaya://team-invite/{token}?server={address}` shows an invitation to a team on the page to make or
join one, by the same rules, but it carries no key.
`pitaya://s/{id}?server={address}#k={key}` shows the public note of someone else, like the `https`
link that a person pastes in "Open Public Note…". The server is named first and asked only when the
person goes on, without an account. The note is the text of a stranger, so it shows in a dialog and in
no file: its links lead only to the web, its pictures are only those that came with it. None is an SVG,
and their size in memory has a limit, because a small file can hold a huge picture. The link is not kept, because its key opens the note. Only "Save a Copy" writes into the vault.
After a purchase the link only makes the app ask the server again. Links carry secrets, so logs name only their kind.

### Note history

- `vault` keeps the text that a write replaces, before it writes. Typing keeps one version in five
  minutes. Everything else that replaces a text keeps it always: actions, sync, a restored version,
  and another program that changes a note which is open here.
- `edit_note` keeps the text before each change of a property, a task or a tag, so that such a change does
  not count as typing.
- Each note has a folder in `.pitaya/history`. `index.json` says which folder belongs to which note.
  A folder whose note was renamed says so itself in `note.json`, so an index that is damaged or gone is made
  again from the folders. A change of the index touches only its own notes, because the old app may
  have the vault open too.
- Whether a version is due while someone types is known from memory. A save reads nothing for that.
- All versions of the last 24 hours stay, then the last one of each day for 30 days, and 200 MB in
  all. `OpenVault` tidies up shortly after the vault opens and then every hour.
- Versions and comments follow a note into the trash and back, so a new note with the same path
  starts without them. Deleting for good deletes them too. The trash never empties itself.
- A restored version is an edit in the open note, so undo takes it back. The text that it replaces
  is kept first.
- `history_ui` knows no server. `sync_ui` gives it the versions there through `RemoteHistory`, and
  the ones on this computer show without waiting for them. The deleted files that only the server
  has come the same way. Restoring one writes a file in the vault, which then syncs like any other.

### Saving

- A document has one worker. It reads and writes the file one step at a time, so a save never races
  a reload of the same note.
- Text is unsaved when the buffer is newer than the version on disk. `OpenVault` holds every unsaved
  document, so closing a view cannot drop text.
- When the file changes under unsaved text, `Document` merges both from the last text that they shared.
  The merge is one undo step. Changes of the same lines are left to the user, and every save tries the
  merge again until then.
- A write names the revision that the text is based on. When the file holds another one, nothing is
  written and the file is read again.
- Right before a save, `Document` writes into the text who edited the note and when, in notes that
  have these properties. Only text of the person gets this stamp: what comes from the file, by sync or
  another program, causes no save. The stamp is no undo step (`Buffer::amend`), and a save that finds
  a changed file takes it back before it merges. `VaultProperties` gives the open vault what to write.
- `sharing_ui` tells `VaultProperties` who can be an author: the account and the members of a shared
  vault. Without an account the person is this computer, whose id is in `state.json` of the app.
- While a note cannot be saved, its text is also kept as a draft in `.pitaya/recovered`.
- `Vault::set_permission` says what this person may change, and the vault refuses the rest with
  `Error::ReadOnly`, whoever writes: the editor, a command or a plugin. A `Document` that may not
  change has a read-only `Buffer`, which only a reload from the file changes. Unsaved text that it has
  at that moment goes to the drafts.
- Closing a tab, a window or the app waits for the save. When that fails, the user keeps the tab open
  or closes it and keeps the draft.
- When the system ends the app, it does not wait. The last texts are then written at once, on the main
  thread.
- Renames and moves hold the documents they touch, so no save goes to the old path.
- A rename or move that the user asks for goes through the `FileMover`, so that links stay right.
  `Workspace::move_file` answers whether the file moved, for code that goes on after it.
- **A note outside of a tab.** `Workspace::note_view` gives a view that shares the document of the
  note. Whoever shows it hands on `Item::is_unsaved`, `source`, `flush` and `abandon`, as the peek of
  `database_ui` does.

### Commands

A command is a GPUI action with a label. The palette, the key bindings, the menu bar and the context
menus read the same `Commands` registry. The id of a command names it in `hotkeys.json` and among the
latest commands. Commands go on to `settings_ui::Hotkeys`, which alone binds their keys, with the changes
of the vault in front. An action runs where the focus is, so "Rename" in the file tree is about the
selected row and elsewhere about the open note. `Panel::target` decides that. A command that belongs to
the text, such as "Bold", has the scope `Editor` and leaves its keys alone everywhere else.

`Command::menu` and `Command::file_menu` put a command into the menu bar and into the context menu of
the file tree, also while the app runs. `Workspace::target` is the file that the user clicked.
`Command::submenu` gathers commands of a group under a title, such as Find.
`place_menu`, `folder_menu`, `folder_page_menu`, `note_menu` and `page_menu` do it only for some rows.

A folder can show as one item in the file tree: a click opens a note of it. The tree does not list the
files right in such a folder, only its subfolders. `OpenVault::folder_pages` has these folders, and `database_ui`
keeps it up to date from the index. A command on such a row gets the folder as its target, and
`Workspace::target_file` is the note.

### Settings

`OpenVault` owns the `VaultConfig` of its vault. It is read in the background with the vault, and
`VaultEvent::ConfigChanged` updates it, so a change by hand and a change in the settings window take
the same way. Whatever a setting changes observes its store.

There is one theme and one keymap for all windows. They follow the vault window in front, and
`set_active_vault` tells the settings window which vault that is. The settings window itself never
counts as the window in front.

`workspace::shell` lists the fields that the app acts on, for `provide_fields`. The settings window shows
no control for another field. Its value stays in the file, because the other apps use it.

The sidebar of the settings window has three groups, `PageGroup`. A crate adds a page of its own with
`SettingsPages`, or a `PagePart` when what it has belongs on a page of the app, such as the account on
General. The entries of both are found by the search.

Writing mode is a setting of the computer, so every window has it. The sidebars are set aside, which
does not change the session, and a status item stays only with `StatusItemKind::show_while_writing`.
`Editor::set_centers_caret` keeps the line of the caret near the middle, also at the end of a note.

The context menu of a note's text is `text_menu` in `markdown_ui`. Another crate adds to its Insert
menu with `NoteEditor::add_insertion`, and items that depend on the text with a `MenuSource`. Where the
system has no menus for the app, a submenu opens in the place of the menu it is in. The app
draws the choices of a `ui::PopUpButton` on every system.

### Live Preview

`NoteView` holds the `markdown_ui::LivePreview` of a tab, which owns its editor. Files that are not
Markdown have a plain editor. `workspace::look` applies the theme of the window in front and keeps one
`MarkdownStyle` for all notes with the same editor settings.

`workspace::links` decides what a link opens. Which file a name means is decided by the `LinkFinder`, a
global that the crate with the index of the notes sets. Without one, the names of the files decide. A link never runs a file: what is neither a note nor a document is shown in the Finder.

`LivePreview::set_missing_links` gives links that lead to nothing the color `--link-broken`. It asks for
each link while it draws the text around it, so the answer comes from the snapshot of the index that is in
memory. `live_index::show_missing_links` asks again after each new snapshot, and only what has another
answer is drawn again. Only the files on this computer count: a note that the user may not read looks
like one that does not exist.

### Tables

- A table is not a widget. Each row stays a line of the buffer, and `editor` lays its cells out side
  by side from the `Table`, `Cell` and `Gap` decorations. So the caret, undo, input methods, find
  matches and changes from outside use the same offsets as in any text.
- The text between two cells is not drawn, and a caret cannot stand in it. An edit that reaches into
  it is cut to the cells it touches, so a key never joins cells or rows. Only whole rows and whole
  tables go with their pipes.
- `editor` asks the hook of `Editor::set_cell_edits` how to write text into a cell. `note_text`
  escapes pipes there. A line break becomes a blank.
- Table commands work on the lines as text and write only what changed in them.
- A selection over several cells is a block: its first and last cell are two corners. Copying gives
  its cells separated by tabs, and rows with tabs or a Markdown table are pasted over the cells from
  the caret on.
- Backspace and Cut delete the rows and columns that a block has from one end to the other, or the
  table when it has all of it. Delete, and any other block, only empties the cells.
- `editor` draws the grips, the buttons and the column edges, and tells `Editor::on_table_edit` what
  they ask for. A width that someone gave to a column is not in the note. It lasts as long as the
  editor.

### Writing tools

`markdown_ui::NoteEditor` is the view of a note: its editor with the bars and popups over it. It takes
an `Editor`, and a `LivePreview` when the text is Markdown. What covers the top of the note is told to
it, and it adds the height of its own bars.

What a search finds are ranges that the `Editor` marks and moves along with the text. The current
match is the selection, so hidden text around it is revealed like around any caret.

The `Editor` keeps which ranges are folded, and `LivePreview` tells it which lines can be, because
that depends on Markdown. A caret, a match or a deletion that reaches into a fold opens it.

The reading view is the same `Editor` and `LivePreview` in another state, not a second renderer:
nothing is revealed around the caret, typing does nothing, and a plain click opens a link. The place
in the note, the folds and the blocks of plugins stay when it is switched.

### Native parts

The app draws the row at the top of the window on every system, in `workspace_view::top_bar`: the
buttons of the sidebars, the tabs and the menu of the note. Its free parts move the window. The
buttons take their labels from `Commands`.

What belongs to the system differs, and `ui::window_frame` is the only place that knows it.
`traffic_lights` is the room for the three buttons of macOS, which is zero elsewhere and in full
screen. `window_buttons` are the buttons that the app draws, on Windows and where a desktop for Linux
leaves them to it, on the side that the desktop names. What is at a top corner of the window asks for
them: at the right, the sidebar there or the page when that sidebar is closed.

With several panes, each has its tabs at its own top, and those in the corners have the buttons.

Everything lies on the material of the window: the left sidebar without a surface of its own, the
page of the notes, and the right sidebar beside it. They reach the edges of the window, whose corners,
border and shadow come from the system on macOS. Only the side of the page to the left sidebar is
round. `PanelKind::section` puts a panel of the
left side in the sidebar itself, as the file list and the bookmarks are. `Panel::section_height` says
how high it is, and a panel without a height takes the space that is left. Every other panel of the
left side takes the place of the sections. A row for each view is at the top of the sidebar, and the first,
Files, goes back to the sections. The setting `sidebarViewMenu` puts a menu in the place of the
rows. A `SidebarLink` adds an icon at the foot of the sidebar, beside the name of the vault. It opens a
tab with a command and leaves the sidebar as it is.

The buttons at the top left corner of the window lie over the sidebar and the page
(`Workspace::render_lead`), so they stay where they are while the sidebar opens and closes. Where
they lie on the page, it goes around them (`Workspace::notch`): `page_shape` paints its surface and
border as one path, in the place of the ones of its element. A page that a theme gives a picture, or
notes with a background of their own, cannot have that shape and only leaves room.

The place to drag the edge of a sidebar (`Workspace::render_sidebar_edge`) lies over the sidebar and the
page, which would each keep the pointer from it.

`workspace::history` remembers what a window showed, for back and forward. A tab that closed opens
again where it was.

The right sidebar is an inspector: it is beside the page of the notes, and its button is the last one
of that page. The button is there while a panel is. Several panels are chosen from with a segmented
control at the top, or with a menu when their titles do not fit side by side.

`workspace::material` puts the system's material behind the sidebar. Alerts and menus come from `ui`,
which opens those of the system. `native_ui::allow_material` turns the materials off in open windows
when the settings of the computer say so.

## Sync

`sync` decides, `sync_client` talks to the server and `sync_engine` acts. None of them knows GPUI,
the desktop or an async runtime, because mobile will use them too. They block, so `sync_engine::Sync`
runs an engine on a thread of its own.

`sync_ui` runs it on the desktop. Sync is off until a person turns it on for a vault. Until then
nothing asks a server by itself, and the keychain is read only when the person opens something about
an account, such as the Account, Sync or People page. The Templates list of the Marketplace asks the
server for public templates when the person opens it. The official server is
`https://api.pitaya.software`, and `PITAYA_SYNC_SERVER` names another one when the app is built. The
app takes a server that the person names only after it answers. `SyncSetup` is the one dialog that
turns on sync: it shows the first thing that is missing, which is the server, the account, the vault or the first upload. People sign in and
make an account only on a page of the server, through `BrowserSignInView` or the first page, and the
app never sees that password. The page comes back to a port of this computer, or with
`pitaya://sign-in` when no port opens. So a new sign-in has no keys: a `Managed` vault opens without
them, and `open_keys` asks for the password only when a private vault needs it.
A new vault is `Managed` unless the person chooses otherwise, and says that the server can read it.
A folder with notes and the name of a vault of the account asks first whether the two are the same.
Two folders of one computer never sync the same vault, because the server takes them for one device:
the folder that starts later turns its own sync off and names the other one. `AccountLists` holds
the vaults of the accounts for the Vaults page and, through `settings_ui::VaultGroups`, for the menu
of the vault's name. It asks a server only after a vault syncs or the page shows.
`PITAYA_PLANS_PAGE` is the page about the plans. A build without it
has no button for it, and neither has an account on a server of one's own. The name, photo,
email, password, recovery key and devices change only on the account page of the server, which
"Manage Account" opens with a code that counts for a minute, once. A forgotten password goes to the
same page. A private vault opens on a new computer with the password or the recovery key, typed in the
same field. The app shows the security code, because it checks the key that this computer holds, and
a new recovery key, which it makes with the first private vault. It reads the account again when the
person comes back. Fields for secrets are `ui::PasswordField`, which
gives its text to nobody but its owner and keeps other programs from reading the keyboard while
someone types in it. `ui::copy_secret` asks clipboard managers to skip what it copies.

`SyncAccount::news` tells what the server says about an account: its teams and its invitations. All
who hold it share one connection, which ends with the last of them, so there is none while the
settings are closed. The server repeats nothing, and every new connection starts with a `Reset`.

`sharing_ui::PublicLinks` brings the page of a public note up to date, but not when a person has to
decide first: whoever published the note left the vault, or fewer people can open the note than
before. The page then stays as it is. What was decided on a computer is a value of
`Engine::remember`, so it lasts until the vault gets another link, and no other computer hears of it.

The app opens the vault, passes every `VaultEvent` on to the engine, says through `OpenNotes` which
notes have unsaved text, and gives the address of the official server from its configuration.

- Nothing sends the key of a vault to the server in the clear. A device of the owner or an admin
  seals it for each new member, whose public key the server names. The first key of a member is
  trusted, so a dishonest server that names a key of its own there can open the vault. For another
  key the member waits until a person compared the fingerprints. Everyone reads the fingerprint of
  their own key on the People page, which takes it from the device and warns when the server names
  another one. The link of an invitation holds the vault key after its `#`, so it opens the vault at
  once.
- An excluded note keeps its comments out of sync too, because they quote it. A pattern that names
  one file or folder follows its renames inside the app. The engine follows them itself when it hears
  of the rename, and a scan leaves out names that no event told of, so nothing excluded is sent under
  a new name meanwhile. What the engine knew about an excluded file is only good as an
  ancestor from then on: a file that is missing later was not deleted. `link::set_preferences` sees
  to that while no engine runs.
- The vault does not report the writes of its own process. The engine calls `Vault::report_config`
  for settings and comments that it wrote for another device, and `comments_ui` looks for news there.
- The server decides about access and knows nothing of comments: it takes
  `.pitaya/comments/<note>.json` for any other file. So `Client::change_path_rule` writes each rule
  twice, for the notes and for their comments. The second one can be missing: older apps did not
  write it, and a rename on the server takes the rule of a note along but makes none for comments
  that do not exist yet. The engine of someone who manages the vault adds it, and until then the
  comments wait on their device. What would let more people in is only written when it is the same at
  the next look, because someone else can be changing both rules. A rule of comments whose note has
  none stays, because it can protect versions of deleted comments. The People page offers to repair
  what is missing or different, and removes such a leftover rule only after it asked. A rule that the
  app cannot read is never replaced.
- The server moves the rule of a folder with the first file that is renamed out of it, unless the new
  folder has files already. So the engine sends renames before new files. A folder without files
  leaves its rule behind, and the app says so.
- The versions of a file stay at its old name when it is deleted there, and no rule of the new place
  covers them. So a note that somebody moved and changed while the app was closed is still a rename
  for the server when it kept its name inside a folder with a rule of its own, or half of its lines.
  A note with a rule of its own is found by its name alone. When several new files have that name,
  they all wait, and the old one stays on the server, until a person leaves the name to one of them.
  The versions of a note that went out of sync are erased.
  The server has no request for that, but it drops the versions of a deleted file when another one
  takes its name, so the engine renames a small file that no device shows to it and deletes that one.
  `sync.db` remembers what is to be erased until the server did it.
- The owner of a vault can remove its old versions and deleted files from the server, in "What Takes
  Up Space". The server keeps their entries and marks them as purged. `ServerHistory` leaves these
  out, while the engine still reads their hashes. It must take a version without content as one that
  proves nothing: a note changed on both sides since then becomes a conflict and never loses text.
- A rename takes the versions of a note along. When someone could read the note at its new path but
  not at the old one, the engine sends a new file instead and deletes the old one, whose versions
  stay behind the old rule. Only managers get the rules of a vault, so for everyone else a note that
  leaves a folder with a rule of its own always leaves its versions there.
- Rules belong to paths, so notes that trade names between a restricted folder and an open one would
  trade their readers too. Before anything of such a trade is sent, `trades.rs` restricts the open
  folder like the other one when a manager made it, or only the note when most of its folder stays.
  For everyone else both notes wait, until a manager restricts the place or the trade is undone. The
  server cannot swap two names, so one file takes a detour through a name next to it that no device
  shows, with the access that it had. `sync.db` keeps the detours and what waits. The comments of a
  note follow once the server has its new name. Both folders are restricted then, and the app offers
  the manager to open the one without anything restricted. No manager hears of it when an
  editor moved notes with different names between two folders, whose rule then stays at the old name.
- The server drops the rule of a single file when the file is deleted there, and then everyone can
  read its versions. Only managers may write rules, so the engine of each manager keeps the
  restrictions of single files in `sync.db` and puts one back when its file was deleted. It does so
  once, and never when another file has the name by then. The versions stay open until the app of a
  manager runs. The People page lists these restrictions, where a manager can remove them.
- Erasing has no way back, so it needs a sign that the note moved: a rename in the app, or a file
  that came out of sync while the note was missing. A note deleted in the app, or with a copy that
  was there before, is an ordinary deletion and keeps its versions.
- A file that the person may not send waits like any other that cannot sync, so that nobody takes it
  for synced. The name of one that they may not read, and that is not here, is dropped.
- `.pitaya/sync.db` holds what this device and the server last agreed on for each file. Its content
  can always be found out again, so losing it costs time and questions, but no text. Only the first
  key of each member is lost with it, and the next one is trusted. The engine
  reads the database of the TypeScript engine once and replaces it.
- The server keeps the last 50 versions of a file, so after a long absence it can have lost the text
  from which a merge starts. `vault` tells the text that a write of this app replaced, and `starts.rs`
  keeps it in `sync.db`, encrypted with the key of the vault, while the note has a change that was not
  sent. It goes with the upload, with the file, with the access to it, and when sync is turned off or
  the person signs out. Without it, or without its key, the engine asks the server as before. A change by another
  program, and a note over 1 MB, still need the version on the server.
- The engine has the vault open only for each step on the disk, never while it waits for the network.
  A person can close a vault and open it again during a slow request. The answer that comes too late
  changes neither the files nor `sync.db`.
- `VaultSync` sets the permission of the vault from what the server says about this person, and leaves
  out what does not sync. The app keeps the last limits with its own data, for the time without the
  server. Only the engine gets `Vault::for_sync`, which also writes what the person may only view.
- A change that another program makes to such a file is undone by the engine. The app then says so and
  leads to the copy of the text.
- The engine notes a change before it moves the cursor, and a write to the vault before it happens.
  Work that a crash interrupts is found and compared again.
- It writes to the vault only over the version that it saw. A deletion from another device goes to
  the trash, and only when the file is still what that device deleted. A missing file counts as
  deleted only while the vault itself is there.
- When two versions cannot be merged, the text waits with conflict markers for a person and is not
  uploaded. `markdown` reads the markers as a block with two versions (`BlockKind::Conflict`), also
  between properties, and `markdown_ui` shows each version in a box of its own, with buttons that keep
  one of them or both. Markers in code are code. An edit that takes the last marker away decides the
  conflict. An attachment keeps both versions as two files. The name of the second holds a mark of
  the device and the content, so that no two devices ever mean different files by one name.
- A version number means something only together with the content that it had, because a path that
  became free can count from the start again. The engine checks both before it replaces or deletes a
  file on the server.
- News from the server about a file that waits for a person is forgotten. The engine asks again when
  the wait ends. A note that was shared live is the exception, because the others go on writing in it:
  `merge::merge_around_conflicts` brings the news in and leaves the open conflicts as they are. What
  is new here beside them is sent, and at their place the server keeps what it has. What changed at
  the place of a conflict waits with it. When the server gets the local side of a conflict, someone
  else decided it. Everyone in the note gets the markers as text, so
  a computer that finds them in a shared note takes them for an open conflict and never sends them.
- `collab` holds the text of a note as Yjs does, in two parts named `frontmatter` and `body`, and
  every app has to split a note at the same place. A new note gets its first text from a client whose
  number is a hash of that text, so two people who open it at once share one start. Older
  apps did the same in TypeScript, as `fixtures/sync/typescript/live.json` has it.
- A `collab::Session` takes the time and what arrives, and gives back what to do. On the first
  connection the text of this computer wins only when nobody else is there, it includes the newest
  version on the server, and an older version had all of the shared text (`Action::Weigh`). Someone
  whose connection broke may have written more than any file has. Then this computer takes the shared
  text and sync merges the file with it. What the person wrote before the connection was ready goes
  in as well, unless others changed the same lines. A text that loses is kept as a copy, unless the
  server has it. The same happens to what someone wrote without a connection and may not write any
  more. While several people edit a note,
  one of them keeps its file: the lowest client number among those who can.
- A `collab::Sharing` is a session with the rules about when the note goes on as a file: how long the
  others may be out of reach, who hears of it, and when sync may send the file again. Like the
  session it takes the time and gives back steps. `collab_ui::LiveNote` does those steps in the
  desktop app, and the room simulation of `sync_engine` does them without a screen.
- `VaultFiles::join_room` connects to the others in a note over a WebSocket. Everything that a
  person writes or shows leaves the computer encrypted, also names and cursors. The server sees the
  path of the note, who is connected, and sizes. Something that nobody can open stays on the server,
  and the note opens with the rest.
- `Engine::set_live_role` says what sync does with the file of a shared note. A leader sends it, a
  follower only notes when it has the same text as the server, and without a connection the file
  waits. A computer that leaves waits for what the others still send, so that it neither merges a
  text with itself nor puts an older one in the place of a newer one. What the server got from
  elsewhere and nobody has merged yet is merged by the one who leaves. That includes what the file
  here had before it gave way to the shared text (`Engine::adopt_shared`), which `sync.db` remembers.
- Sync does not write into a note with unsaved text. Several people hardly ever all pause, so for a
  shared note the engine asks the app to save first (`OpenNotes::save`), only when something new has
  to come in, and stands still for up to two seconds until that is done.
- A computer that comes back to a shared note first asks whether the file changed without the people
  who shared it (`Engine::has_left_shared`). Then the note is merged as a file, from the text that
  everyone had. The server may not have that text, so `merge::common_start` works it out from both
  sides: what only one of them has was added, unless an earlier version of the file had that line.
  Lines that do not tell show both versions.
  `sync.db` keeps the text that everyone had when this computer lost the others or left them, so this
  also works after the app was closed.
- A computer that gets the file of a shared note back works out a common text as well, because the
  server can have an older state of what is shared. It keeps its own version as the start when each
  new line on the server has a word that the shared text never had since this computer joined
  (`room_text.rs`). Someone wrote that elsewhere, so both additions stay. It first waits up to
  20 seconds, also when more versions come, because the file can be faster than the room. After a
  break or a restart there is no such proof.
- A line of a shared note can go away and come back before the server gets the text without it.
  Someone who left in between then sends a file that lacks it. The engine remembers such lines until
  the server has a version with what is here (`written_again.rs`), and keeps them. It forgets them
  when the app closes.
- `merge::merge_additions` settles a conflict in which nobody deleted anything and one side has all
  that the other added. The mobile engine does not have this step.
- A role of `Engine::set_live_role` goes along when the note gets another name. The server knows a
  connection by the name of the note, so everyone connects again after the server has the new name.
- `collab_ui::LiveNote` is one per open note, for all of its views. It joins the others only when the
  server offers it and sync says that the server has exactly the text of the file, and only up to
  `collab::MAX_NOTE_BYTES`. Everything else syncs as a file. So does a note whose first connection
  fails, or that gets none for 30 seconds from a server that answers. The status bar says so, and the
  note tries again later. While nothing reaches the server, a shared note waits instead, because the
  others get its changes when the connection is back, and merging files would only guess what everyone
  had. When the note is gone from its place on the server by then, or another one has its name, it
  becomes a file too.
- The server gives each person only a few connections to notes, on all their computers together. So a
  note that no pane shows gives its own back after a moment and syncs as a file. When the server
  refuses one more, the status bar says that the note is not live, and it tries again soon.
- What the others write goes through `Document::receive`. Undo leaves it alone, a person who may only
  read has nothing to save, and it never makes the person here the last editor. While a note is
  shared, only the computer that sends the file writes stamps such as the time of the last edit.
- A text that the person wrote and that is only in the history of the note makes a notice that leads
  there. An older state of what everyone wrote together goes to the history without one.
- Who a cursor belongs to comes from the server, not from what the other computer says about itself.
- The log is in `sync.db` too. `read_log` opens it only to read, so a person can see it while sync is
  off.
- What the server refuses for one file never stops the others. A full vault (507) is a reason of the
  file, and it is tried again when the limit changes, when old versions are erased, and at least
  every half hour. A long wait after an upload (429, a limit for each hour) holds only uploads.
- An upload over 256 KB asks first with `Expect: 100-continue`. Otherwise a server that refuses it
  unread closes the connection, and the app takes that for a lost network.
- The server owns the name and the email of the account. Each answer with the profile renews the copy
  in the keychain, because a person confirms a new email in the browser or on another device.
- Tokens and the private key of the account are in the keychain only. Vault keys are fetched sealed
  at each start and never stored.

Nothing in this repository proves whether the real server starts to count versions again when a
rename frees a path and a new file takes it; the server in the Rust tests can do both. The check in
the engine is a request of its own, so a very short gap stays. Only a server that never repeats a
version for a path closes it.

The phone runs the same engine: `mobile_core` starts it for an `OpenVault` (`vault_sync.rs`) and tells
the app what happens as JSON. `old_sync_state.rs` takes over what the earlier engine in TypeScript
left in its own database: it deletes on the server what the person had deleted, and keeps the versions
that both sides last agreed on.

A note that is open on the phone is an `OpenNote` of `mobile_core` (`open_note.rs`). The text view of the
system shows the source itself. The core tells it how each stretch looks (`note_patch.rs`, `note_look.rs`)
and what to change after each letter, command and undo, with offsets in UTF-16 units. A text from elsewhere
only goes in when nobody typed since the version that its sender knows. Joining both is not its job.

`cargo test -p sync_engine` also simulates several devices that lose the connection and crash, from
fixed seeds. `SYNC_SIMULATION_SEED=7` repeats one run and prints it. A fault that it finds gets a
small test with the exact steps in `tests/it/engine.rs`.

## PDF files

A PDF comes from outside and can make its reader loop, use up memory or crash. The app never reads
one itself: `pdf::Reader` starts the program again with a hidden argument, which `main` handles
before anything else. The child gets the bytes of the file through a pipe, opens nothing but fonts
of the system for text without its own, and answers with pictures, text, links and the outline. It
ends when its pipe closes, when it needs more than 2 GB, and when an answer takes longer than 20
seconds. The app checks sizes before it allocates. Links and entries of the outline open web pages,
mail addresses and pages of the file only.

All places that show a file share one `PdfDocument`, and so one child. That starts when a page is
drawn for the first time, and rests after 30 seconds without a question. After a crash it starts
again only when the person asks for that, and leaves out the page or the outline that it failed on.

## Plugins

Plugins run on Hermes on both platforms. The host-side JavaScript (the `obsidian` module, the
`@pitaya.md/api` module and the DOM bindings) is one bundle that both platforms load.

A plugin's `Worker` is one more runtime on its own thread, with the plugin's permissions and limits.
It ends with the plugin, and one that hangs raises an error in the plugin instead of stopping it.

Hermes does not run WebAssembly, so the bundle translates a module to JavaScript, one function at a
time and only when it is called. That is slower than an engine with WebAssembly and gives the same
results. Instructions for vectors, shared memory and exceptions are not translated:
`WebAssembly.validate` refuses a module with them, and a function that has one throws when called.

Obsidian plugins call the DOM directly, so `plugin_host` owns a DOM tree. The renderer of each
platform draws that tree natively. Obsidian's API is implemented from its published MIT type
definitions, its documentation, and the calls that published plugins make. Nothing is copied from
the Obsidian application or from a plugin.

The host does what the bundle cannot do or must not decide:

- **Markdown.** Plugins register processors, and a `PluginEvent` tells the host which languages and
  how many general ones there are. The renderer passes the HTML of a section to
  `Plugin::render_section`, draws the nodes that come back, and calls `release_section` when the
  section leaves the screen. When several plugins change one section, the renderer passes the result
  of one to the next.
- **Styles.** `getComputedStyle` and `document.styleSheets` go through `css`, with the sheets that
  `Host::style_sheets` gives. Sizes and positions come from `Host::layout_boxes`, for
  many elements at once. `ResizeObserver` and `IntersectionObserver` ask it again after each
  `HostEvent::LayoutChanged`, which only a plugin that observes something gets.
- **Suggestions.** `EditorSuggest` has no popup of its own. While a person types, the application
  asks with `Plugin::suggest` and shows the text of what the plugin rendered in its own list, and
  `Plugin::choose_suggestion` lets the plugin insert one.
- **Menus.** `PluginEvent::MenuShown` describes a menu, which the system draws, and
  `Plugin::close_menu` says what the user chose. Icons for Obsidian's ribbon are commands.
- **What the user types.** The renderer changes its own copy of a control at once and sends the
  text with a revision. A value that the plugin set before it knew of that revision is dropped, so
  a slow plugin never undoes typing.
- **Databases.** Each plugin's `indexedDB` is one `redb` file at `Host::database_location`. The host
  deletes that file together with the plugin.
- **Dragging.** The renderer says where a drag starts, which element the pointer is over and where
  it ends. `dom/drag.ts` makes the events of HTML out of that, because only there is known what the
  plugin prevents. `Mutation::SetDragged` names the element that the renderer shows at the pointer.
- **Hashes, keys and AES** run in Rust, behind `crypto.subtle` and Node's `crypto`.
- **Permissions.** `bridge.rs` checks every message. `.pitaya` and `.obsidian/plugins` are closed to
  plugins by every spelling, except for a plugin's own folder. An Obsidian plugin declares none, so
  turning it on grants all of them. In a `.git` folder, a plugin cannot change what
  git runs or what points git to another place: a hook would run code outside Hermes. `plugins:read` gives the ids of the other enabled plugins.
  `workers` allows up to eight more threads.

In the desktop app, `plugin_ui` has one `Plugins` for each open vault:

- `installed.rs` finds plugins in `.pitaya/plugins` and `.obsidian/plugins`. The ids of those that
  are turned on are in `enabledPlugins` of `.pitaya/local.json`, which stays on the device. None
  runs while the device setting `plugins.allowCommunity` is off.
  `pluginPermissions` in the same file keeps what the user agreed to for each. A plugin whose
  manifest asks for more waits until the user agrees again. The vault does not report changes in
  `.obsidian`, so the settings page looks there when it opens and has a button to look again.
- `resources.rs` loads the pictures of a plugin. An address can carry data out, so pictures from the
  web need the `network` permission, and those of the vault need `vault:read`.
- `app_host.rs` is the `Host`. A call that needs the main thread waits on the plugin's thread, never
  the other way around. `files.rs` is the one place where paths of plugins become paths of the vault.
- `storage.rs` keeps the `localStorage` and the database of a plugin in
  `.pitaya/plugin-data/<id>`, which stays on the device and cannot be made again. `Plugins::forget` deletes both.
- `web.rs` sends the web requests of plugins, without cookies. It checks each redirect, leaves the
  keys behind when the server changes, and has a limit for time and size.
- Links that a plugin asks for follow the rules of `notes_index`. The guest has simple rules of its own
  for a host without an index, which is every host but the desktop now.
- `secrets.rs` keeps the secrets of plugins in the keychain of the system, for each vault apart.
- `notifications.rs` hands the notifications of plugins to `native_ui`. A click opens the vault. GPUI
  does not tell whether the user lets the app notify, so plugins hear that they may.
- `blocks.rs` draws what processors make of a block. The source shows, or the last result, until the
  plugin answers, so a slow plugin does not hold up typing.
- `texts.rs` shows other texts in place of what the inline rules of a Pitaya plugin match, such as `→`
  for `->`. The plugin gets the plain texts of the note, never code or addresses, so it needs
  `vault:read`. It gets each text once, and the ones that show stay until it answers.
  An exported file asks for them too, and `export` puts them where the note has plain text.
- `exported.rs` gives an exported file and a public page what plugins change in them. It waits up to
  ten seconds for the plugins that are starting, so that a page keeps their texts while the app opens.
- `rewrites.rs` compares a text with what a `semantic` rule makes of it, and `run_widget.rs` draws the
  parts that differ. The rest stays text of the note. A link there sends the `OpenLink` of
  `LivePreview`, so it follows the rules of the links in notes.
- `marks.rs` reads the `styles.css` of a Pitaya plugin with the `css` crate and gives the look of a
  class as a `theme::TextLook`. Only what fits in a line counts, so a plugin never moves the text.
- `leaves.rs` and `plugin_view.rs` show each leaf as a tab or a panel. A pane has one tab for each
  view type and file. `modal.rs` puts the dialogs of a plugin over the window.
- `folds.rs` asks plugins what they fold, a moment after the last edit and in short turns, so that
  typing never waits for them. `LivePreview` moves the folds with the text until the answer comes.
- `callouts.rs` gives each note the types of callouts that Pitaya plugins declare, with their colors
  read in the theme that shows. An exported note and a public page get them in the light theme.
- `property_types.rs` gives the properties of the vault the types that Pitaya plugins declare. The
  plugin checks a value on the background thread that plans the change of the note, so neither
  typing nor drawing waits for it. A field that is being typed in checks only the base type.
- Views of `definePlugin` plugins return a description, which `packages/plugin-guest/src/pitaya`
  turns into elements of the same leaves and dialogs. `crates/dom_view/src/views.css` styles them. A
  pane tells the plugin when it is on the screen, and only then does the view run. On a phone
  `plugin_host` gives that description itself as `PluginEvent::ViewChanged`, without elements.
- `page.rs` draws what a plugin puts on the page itself, such as a list under a field. It lies over
  the window that the user is in, and takes the pointer only where it draws something.
- `plugin_settings.rs` is the page of a plugin in the settings window: the tab that an Obsidian
  plugin draws, or the fields that a Pitaya plugin declares.
- `contributions.rs` adds commands, tabs, panels and settings pages to the lists of the app, which all
  vaults share, and takes them back when the last vault stops the plugin.

`marketplace` reads two lists from the branch `catalog` of
[pitaya-md/marketplace](https://github.com/pitaya-md/marketplace): `catalog.json`, with the checked
version of each item and the SHA-256 of its files, and `blocks.json`. The last ones that it read stay
in the folder of the app, `marketplace/`, so the page opens at once and works without a connection. An
installation reads the blocks again, and without them nothing is installed. The files come from the
release of the author into memory, and are checked before the vault changes: each digest against the
list, then the id and the paths.
The files go into `.install-<name>` next to the plugins, the earlier version moves to
`.previous-<name>`, and the new one takes its place. An update keeps every file that is not code
of the earlier version, and is refused when the folder holds something else or a link. `clean_up` runs when a vault opens and ends what a crash interrupted. `marketplace_ui`
lets one installation at a time change files, through `Plugins::change_files`, which keeps the plugin
from running meanwhile. A new plugin stays off until the user turns it on.

A blocked plugin does not run, also when it is on: `marketplace_ui` sets `BlockedPlugins` from the last
blocks that it kept before the first vault opens, and reads them again at the start and every six hours
while plugins are allowed. Its switch stays as the user left it, so it runs again when the block ends.

Mobile shows the same lists and installs with the same code, through `Marketplace` of `mobile_core`.
Its plugins still run in TypeScript, in the page of the note: that page waits for the last blocks before
it starts a plugin, and never evaluates the code of a blocked one.

The limit for one turn counts the processor time of the plugin's thread, so a busy machine does not
stop a healthy plugin.

Compatibility is a measured number, not a claim. The corpus runner loads the 100 most downloaded
community plugins on a sample vault and reports three numbers apart: how many start and stop, how
many do what they are for in a functional check with an expected result, and how many touch no
missing API. It also opens their views, runs their commands, and ranks what is missing.

## Languages of the app

The English of a text stays where it is shown, inside of `tr!`, and is the key of its translation in
`crates/<crate>/languages/pt-BR.json`:

```rust
Button::new("add", tr!("Add View"))
tr!("Moved to {folder}", folder = path.parent())
tr!("Open", context: "state of a task")          // the key is "Open (state of a task)"
tr!(count, one: "{count} note", other: "{count} notes")
```

- A text without a translation does not compile, nor a translation that lost a value. Values have
  names, because the order changes between languages.
- A text without values is a `Text`: two static strings, chosen when it is shown. Keep a `Text`, not its
  string, in whatever outlives a change of the language. With values it is a `String`.
- A crate with translations has `language::translations!();` in its root, and the feature
  `test-support` of `language` in its dev-dependencies. Its tests then fail on a text that should be in
  `tr!` and on a translation that nothing uses. What is the same in every language, such as a name, is in
  `languages/same.json`.
- Write whole sentences. One that is put together from pieces cannot be translated.
- The messages of errors are in `tr!` too: `#[error("{}", tr!("the vault is closed"))]`. No decision may
  depend on the text of an error, and what keeps one in a file has to know it in every language
  (`language::in_every_language`).
- The error log, commands for a terminal, what agents and plugins get, and what the app writes into files
  of a vault stay in English. Whoever passes an error there makes its text inside of
  `language::in_english`, as the log does. Log an error before it is a text for the person.
- `settings_ui::follow_language` chooses the language when the app starts and changes it while it runs,
  which draws every window again. What is not a view, such as the menu bar, observes `LanguageInUse`.

## Language models

`language_models::ChatGpt` is the account of a person whose ChatGPT plan pays for what they ask. It
follows OpenAI's
[ChatGPT plan use in open-source apps](https://developers.openai.com/siwc/token-sharing-open-source).

- The person signs in in their own browser. The answer comes to a port that listens on this computer
  only, and closes after the answer with the right `state`.
- The keychain keeps the token that renews the others, under `services::MODELS`. The token of the
  requests is only in memory. When the keychain refuses, all of it is only in memory, and
  `Account::ends_with_the_app` says so.
- OpenAI ends a token when it renews it, so only one renewal runs at a time, and the app has to call
  `ChatGpt::close` before it ends. `pip_ui::PipAccount` does.
- After a sign-out the entry keeps the client that OpenAI gave to this computer, without a token or an
  email. OpenAI asks for that, or each sign-in would add another Pitaya to the person's settings.
- An error has only the code that OpenAI sent, never its message, which could repeat a token.

`language_models::Anthropic` asks the Messages API with a key of the person. Anthropic does not let other
apps sign in with a claude.ai account or use its plans, so there is only the key.

- `KeptKey` keeps it in the keychain under `services::MODELS`, once Anthropic accepted it. A refusal of
  the key never repeats what Anthropic said, which could have a part of the key.
- Anthropic refuses a thought of a model when anything before it changed: an earlier message, the tools or
  the instructions. So a request only adds to the one before, and `agent` drops what the model wrote for
  itself when it has to change the past, for example because a note was taken back.
- Only models that decide by themselves how much to think are offered, because one request has to fit them
  all.
- Another model never answers in the place of the chosen one. When Anthropic declines a question, the
  panel says so, and the person can choose another model.

## Errors

`log` writes to the terminal, as before. `pitaya::error_log` also keeps warnings, errors and panics in
`logs/Pitaya.log` in the folder of the app's own data, with the file before it as `Pitaya.old.log`.
Each has 1 MB at most. Help > Show Error Log shows the file. The app sends it nowhere. A released app
has no names of functions, so the frames of a panic have their address in the program; see "Symbols" in
[release.md](release.md).

A person may give the file to somebody else, so it must not tell what the notes say or how they are
called. A `VaultPath` shows as `[hidden]` there, also inside of another error. So does what is quoted,
an address, or next to a path. Crates that repeat the text of others, such as plugins, themes,
templates and libraries, are only named with the line, and that is how a new crate starts:
`TOLD_IN_WORDS` lists the others. Keep a name, also one of a
person, a group, a property or a tag, in quotes when an error of those crates has it. A `SyncPath`
needs `{path:?}`.

## Updates

`updates` finds, checks and installs a new version. It blocks and draws nothing.

- A release on GitHub has `pitaya-update.json` and `pitaya-update.json.sig`, the Ed25519 signature of
  its bytes in Base64. The manifest names the version, the channel and one package for each platform
  with its size and SHA-256 digest. The signature is checked before the manifest is read, and
  the digest before a package is unpacked, so the server does not have to be trusted.
- The stable channel reads the latest release and refuses a beta version. The beta channel takes the
  newest release that has a manifest. A beta version always follows the beta channel. A version that
  is not newer is never offered, even with a genuine signature.
- A download goes on where it stopped. Everything is prepared before anything of the app changes.
- The new app waits next to the old one, on the same disk. An AppImage is replaced by a rename, and
  the bundles of macOS trade places in one step. A disk that cannot do that, such as one with HFS+,
  gets two renames: when the computer stops between them, the old app is still there as
  `.Pitaya.app.<version>.update.part`, and a person has to give it its name back.
- On Windows the package is the installer itself. It starts as the last thing before the app ends, and
  replaces the app once nothing uses it any more. The failure is written down before that: a new
  version removes the note at its first start, and the old one shows it when the installer gave up.
- One process at a time prepares, cleans up and installs. The lock is on the folder of the app,
  or on a file in the folder of the updates on Windows, and the system frees it when the process ends.
- The files of updates are in `updates/<digest of the place of the app>` of the app's own data. Only
  folders named like a version, and files named like an update next to the app, are ever removed.
- Any other copy, such as one from a package manager or outside of the Applications folder, does not
  replace itself. The person gets the page of the release.

`updates_ui` looks for a version ten seconds after the start and every six hours, unless the setting
is off, and downloads one that can be installed. It is installed when the app ends, or right away
with Restart Now, and always after the notes are saved. A version that could not be installed is told
at the next start, and then waits for Restart Now. The first start of a new version shows its notes
once, in a tab of a temporary kind: `ItemKind::temporary` keeps it out of `workspace.json`, and no file
holds it.

A version that can be installed is offered once, in a toast that waits for an answer. The file
`updates/announced` names the last one, so neither a check nor a restart offers it again.

The status bar shows a check that the person asked for, each download, and a version that waits. A
check that starts by itself fails in silence there, because the next one comes soon, and only the
settings tell about it. The words of the system about a failure are in the log.

The repository and the public key come from `PITAYA_UPDATES_REPOSITORY` (`owner/name`) and
`PITAYA_UPDATES_KEY` (SPKI in Base64) when the app is built. A build without them has no command and
no choices for updates, and never asks for a version. Its settings show its version and say that it gets
no updates.

## Themes

Themes are ordinary CSS files. Both apps resolve them in `css` and `theme`, and `theme_settings` adds what
the person changed. Mobile gets the result through `mobile_core`: the colors of its native screens, and
the variables that its WebViews put over the CSS of the theme. What the tokens and hooks mean for each
part of a note is decided in `note_style`, without a toolkit, and `markdown_ui` only turns that into GPUI
styles. In the same way `note_text` decides what each range of a note is (`visit_parts`), such as syntax
that hides until the caret is there or the place of a check box, and `markdown_ui` makes the decorations
and widgets of the editor from it.

### Options of a theme

A theme lists options in its manifest, and `theme` turns the choices of the person into classes and
variables of `body` before it resolves the CSS.

- An id becomes part of a class or a variable, so `OptionName` holds only lowercase letters, digits
  and hyphens. Colors and numbers are read and written again, never copied into the CSS as text.
  Their class is on `body` only while the person has a value of their own.
- An option that is not valid is left out, and the theme loads without it.
- The choices are in `appearance.themeOptions` of `.pitaya/app.json`, by the name of the theme, so an
  update or a removal of the theme leaves them alone. A choice that the theme does not accept has no
  effect and stays in the file.

### Fonts of a theme

A stylesheet names fonts in the folder of the theme with `@font-face`. They come from strangers, so
`font_files` reads each of them before the system does.

- `theme` accepts only paths of `.ttf` and `.otf` files inside the theme. `settings_ui` follows links
  and refuses what they lead to outside of it. A font of 32 MB, more than 64 fonts, or 64 MB for one
  theme are too much. A font that is damaged or lacks a basic letter or digit is left out, and the
  theme goes on without it.
- A few kilobytes can ask for more drawing than a computer ever finishes, with glyphs or programs that
  call each other. `font_files` counts that before anything draws the font, and refuses it.
- Only the fonts of the theme in use are read, outside the main thread and after the vault opens. The
  window shows the fonts of the computer until they are there.
- The system cannot forget a font. So each family gets a name made of the digest of its files, and
  `ui` maps what the theme calls it to that name while the theme is in use. Two themes can call
  different fonts the same, and a theme that is gone leaves no font behind in the lists.
- A family that the person chose on the Appearance page and that the computer has stays the one of the
  computer.
- Systems differ in how they draw a font with many weights. The weights that text is drawn with
  become fonts of their own. A family without an italic font gets one that leans, as in browsers.
- Exported pages and PDFs have the fonts of the computer only.

### Icons of a theme

A theme replaces an icon with a variable that names an SVG in its folder, such as
`--task-checkbox-checked-icon: url("icons/done.svg")`, or an icon of the app, such as
`--callout-tip-icon: lucide-lightbulb`.

- `icons::IconName` is the only list of the icons of the app. Each has one file and the names of Lucide
  that it stands in for, which plugins, themes and Obsidian use. To change a drawing, change its file.
  On macOS `native_ui` draws the same files in the menus of the system.
- `IconPlace` in `theme` is the only list of the places that take one. The variables, what is drawn, and
  what comes from Obsidian start from it. To add a place, add it there and draw it with
  `ui::Icon::place`, or with `ui::theme_icon`, which gives nothing when the icon of the app stays.
- The path follows the same rules as that of a font, and the files are read and downloaded in the same
  way. The window shows the icons of the app until those of the theme are there.
- Icons come from strangers, so `icon_files` reads each SVG and writes a new one with only its shapes.
  It opens no other file, and refuses what is too large, has effects, or shows nothing.
- GPUI draws an icon as a shape in the color of its place. So an icon never brings a color that hides
  it, and the roles for screen readers do not depend on it.

### Background pictures of a theme

A theme puts a picture behind the window, the sidebar, the main area or a note with `background-image`.

- `Hook::holds_picture` in `theme` is the only list of these places, and `Theme::picture` tells the file
  and how it fills the place. The files are found, read and downloaded like the others of a theme.
- Pictures come from strangers, so `picture_files` looks at the kind, the size and the frames before
  anything is decoded. It writes an SVG again with only its shapes, and refuses one with effects or
  with many layers inside of each other, which would take the memory of as many pictures.
- `ui::theme_pictures` decodes only those that the theme shows, outside the main thread, and lets go of
  them with the theme. `ui::theme_picture` goes first in the element of its place.
- A picture can have any color, and text comes over it. So `ui` compares the colors in it with those of
  the text, the links and the focus ring, and covers it with the background color of the place, as much
  as the contrasts ask for. That takes too long for the main thread with a colorful photo, so the
  picture shows once it is known. What is fainter than text is lost on a picture: the selected row of the
  sidebar gets a line around it, and the box of an open task the color of muted text.
- A part without a background of its own shows the picture that is behind it. `workspace::look` decides
  that for the sidebar, the main area and the notes.

### Imports

Every import from another app runs in the background, and a vault has one at a time.

- `Target::bring` decides where each file goes before the first one is written, so that links are right
  from the start. A note arrives with the files that it shows, or not at all, and replaces nothing.
- `vault::Arrivals` takes files in groups, and the vault tells each group once. The index and the sync
  therefore do not start again for every note.
- Cancelling, an error or a vault that closes stops after the files in hand, and what arrived stays.
  An import does not keep its vault open.
- `Record` has what came, by the key that the other app gives it, in `import-records/` among the data of
  the app on this computer. Importing again brings only what is not here, and never changes a note that
  came before. It follows notes that move. A note that was deleted comes back, and the result says so.
- An app that exports a folder of Markdown needs no crate: `Tree::bring` takes the folder as it is.
  Any other is one crate that reads its files and gives `Target` an `Incoming` for each. Both are an
  entry of `exchange_ui::apps::OtherApp` with an icon.
- Names from the other app are not trusted: a path that leaves the folder or is hidden is refused.

### Themes from Obsidian

Obsidian is not part of Pitaya. Its themes are a foreign format that `obsidian` converts once, when
the user imports a vault or takes over the settings of one, as Zed does with themes of VS Code. What
comes out is an ordinary theme in `.pitaya/themes`, which nothing else needs to tell apart.

- The converter resolves the CSS with `css` against a small page of the elements that Obsidian's
  public documentation names, once without the theme and once with it. Only what the theme changes
  becomes a variable of Pitaya. The defaults are Pitaya's own values: nothing comes from the
  Obsidian app.
- Text, hints and the backgrounds behind text keep a least contrast, so that a theme cannot make the
  settings unreadable. Headings keep the colors of the theme.
- Parts that Pitaya has a selector and no variable for, such as folders in the tree and the box of a
  task, become rules. A color that is the accent, or that each kind of callout has, is left out,
  because Pitaya knows it better than a fixed value would.
- The page is resolved a second time with the pointer on every part. What a theme changes there
  becomes the `:hover` rules.
- Links have the color of the theme in their text, as in Obsidian, and links to notes that do not
  exist are fainter. A link with the accent follows the accent that the person chooses here.
- A file over 16 MB and a symbolic link are refused. The work runs outside the main thread, and a
  theme that fails is named at the end of the import.
- The vault of Obsidian stays as it is, and a theme or a setting that the Pitaya vault already has
  is never replaced. Where the settings of the vault sync, the themes come without changing the
  look, which would change for everyone.
- Themes declare options for the plugin Style Settings in comments of their CSS. `theme/options.rs`
  tries each value on the page and offers the option only when something changes that Pitaya has. An
  option that does nothing alone is tried with those that the theme names next to it. A color and a
  number are tried with three values: what follows them in a straight line is written with
  `color-mix` or `calc`, and the rest is left out.
- The defaults that the theme declares apply only when the plugin was on, as in Obsidian. What the
  person chose there comes along with the look, and the import says how many choices were left out.
  Options are tried one at a time, so the switches and selects that the person had changed get one
  more rule with how they look together.
- A gradient comes along where Pitaya draws one, which is between two colors. Elsewhere the color in
  its middle stands for it.
- The boxes of tasks always show, an open one never looks done, and the name of the selected note can
  be read. Where the colors of a theme do not give that, those of Pitaya stay.
- The fonts inside the CSS or in the folder of the theme become files in `fonts/`, unpacked, when what
  comes out uses them. Nothing is downloaded. The import says which fonts stayed out, and why.
- The icons of tasks, bullets, callouts, files, folders and arrows become files in `icons/`. A drawing
  in the place of the arrow of a folder that is another one while it is open is that of the folder, as
  Pitaya shows both. Icons by the name or the extension of a file stay out. A mask or a background in the CSS
  gives one, and so does `--callout-icon`, with an SVG or the name of an icon of Lucide. A name stays
  a name, for the icon of `icons` that stands in for it, and needs no file.
  An icon with many colors, or with a name that is not there, stays out, and the import says so.
- The pictures behind the window, the sidebar, the main area and the note become files in `images/`,
  also those in `::before` and `::after` of these parts. What Obsidian shows over the picture of the
  window becomes the background of the sidebar and of the main area. A picture that repeats or has a
  size of its own stays out, and so does one of a kind that Pitaya cannot read, such as AVIF. The
  import says so.
- Other images, layout and options with free text do not come along.
- Files that Obsidian excludes stay in its file list and leave only the search. Pitaya takes excluded
  files out of both, so the import excludes nothing: its result has the patterns, ready for the
  setting. Hotkeys do not come along, and the result says so.

### Plugins from Obsidian

An import copies the plugins of Obsidian into `.obsidian/plugins`, where Pitaya looks for them and
where they expect to be. `obsidian` only copies: running them is the work of `plugin_host`.

- They come turned off. Those that were on in Obsidian are listed after the import by
  `plugin_ui::PluginOffers`, with what they could do, and one button turns on the chosen ones. Being
  on in Obsidian is never taken for the user's agreement here.
- The settings of a plugin (`data.json`) come along. Links, hidden files and `node_modules` do not. A
  plugin over 100 MB, or whose id is not safe as the name of a folder, does not come.
- A plugin that the vault has already, in either folder, keeps its files and settings.
- Someone who opens the folder of their Obsidian vault uses the same files in both apps. Pitaya keeps
  which plugins are on in `.pitaya/local.json` and never writes `community-plugins.json`,
  `appearance.json` or the code of a plugin there. The exception is `data.json`: a plugin saves its
  settings there in both apps, and the last one that saves wins.
- `tried.txt` has the versions that `tools/obsidian-corpus` ran, and whether they start. The list says
  which plugins do not start yet, and calls any other version not tried. After a change of the host or
  of the pinned versions, run the corpus and then `bun run --cwd tools/obsidian-corpus tried`.

## Compatibility constants

`cortex/*/v1` strings are inputs to key derivation in the sync protocol. Changing one makes existing
encrypted data unreadable, so they keep this name. The default addresses of the sync server, the
website and the registry change only once the new ones answer.
