# Desktop parity

What the Electron app did, read from its last commit (`git show 8c1d317^:apps/desktop/...`), and how
much of it the GPUI app does. The migration is complete when every row says "done" or "decided
against".

- **done**: works in the app.
- **partly**: works in the app, with parts missing.
- **data only**: a crate has the logic, and the app does not use it yet.
- **no**: nothing yet.
- **decided against**: left out on purpose. The row says what does its job.

Change the row in the commit that changes the state.

| Area | Feature | State |
| --- | --- | --- |
| Files | File tree: new, rename, duplicate, delete, move, reveal, copy path, bookmark, export, save as template | done |
| Files | Vaults: open, create, recent, switch, close | done |
| Files | External changes, atomic writes | done |
| Files | Trash and deleted notes | done |
| Files | Recovered texts (new in Pitaya) | done |
| Files | Excluded paths, hidden files | done |
| Window | Tabs: pin, close others, reopen, recent order, going to one by its number | done |
| Window | Splits, and dragging tabs and files to other panes and to their edges | done |
| Window | Left sidebar, ribbon, right sidebar | done |
| Window | Note header: folder, title that renames the note, bookmark, Open Database | partly: who edited last and when is left out, since `sync.db` does not keep the author of a note |
| Window | Status bar: words, characters, selection | done |
| Window | Status bar: cursor, mode | done |
| Window | Several windows, restored state | done |
| Window | Menu bar with Help and About, Dock menu with the recent vaults, context menus, dialogs | partly: Report an Issue is missing, since nobody chose where it leads. Check for Updates shows in a build that knows the releases, and what is new is on the Updates page of the settings |
| Window | Native window effects and toolbar | done |
| Window | Back and forward between notes (new in Pitaya) | done |
| Window | Command line and deep links | partly: vaults, folders and notes on the command line, `--help` and `--version`; links for a new password, the end of a purchase, invitations, public notes, templates and the marketplace. The pages of an invitation and of a public note on the server do not open this app yet, so their addresses are pasted |
| Window | Onboarding and first run | done, without a color for a vault. The phone follows the same steps; choosing what shows of a folder, the list of waiting invitations, and the notice of an unconfirmed email are screens or hidden sections until the phone core does them |
| Window | Writing mode, with the line of the caret near the middle | done |
| Window | Command palette with recent commands | done |
| Window | Shortcuts: defaults, rebinding, scopes | done |
| Writing | Note editor, undo, autosave | done |
| Writing | Live Preview | done |
| Writing | Reading view | done |
| Writing | Source mode | done |
| Writing | Side by side | decided against: a split pane in reading view does that job |
| Writing | Slash commands | done |
| Writing | Autocomplete: links, headings, blocks, tags, mentions | done |
| Writing | Following links: web, notes, headings, blocks, tags, footnotes | done |
| Writing | Formatting commands and selection toolbar | done |
| Writing | Context menu of the text: format, Turn Into, Insert, the table, copying and duplicating lines | done |
| Writing | Closing brackets and quotes, and markers around selected text | done |
| Writing | The bracket that belongs to the one at the caret, and a faint background on the line of the caret | done; a bracket without its other one is not marked red |
| Writing | Find and replace in a note | done |
| Writing | Vim mode | done |
| Writing | Tables edited in the note | done: typing, moving between cells, commands, blocks of cells, pasting from and copying to a spreadsheet, dragging rows and columns, and column widths, which last until the note closes, as before |
| Writing | Folding | done |
| Writing | Images and attachments: paste, drop, storage | done; Paste as Plain Text gives the text or the paths alone; on Linux, files copied in Dolphin are not pasted, because GPUI does not say that they are there |
| Writing | Mermaid diagrams | done: they show in notes, and open large in a window or in a tab. Notes are below |
| Writing | Drawings | done: they show in notes, and open on a board in a window or in a tab. What Excalidraw did beyond that is below |
| Writing | Formulas | done: in notes, exported HTML and PDF |
| Writing | PDF viewing: zoom, find, copy, links, small pages, outline, pages in notes | done |
| Writing | PDF viewing: sharp pages above 16 megapixels, printing | no; the Electron app had no printing either |
| Knowledge | Search in the vault, quick switcher | done |
| Knowledge | Backlinks | done |
| Knowledge | Links that stay right after a rename (new in Pitaya) | done |
| Knowledge | Another color for links to notes and files that do not exist (new in Pitaya) | done in the text of notes; links in properties, embeds and exported files look like the others |
| Knowledge | Outline | done |
| Knowledge | Tags: tree, page of a tag | done |
| Knowledge | Tags: picker, rename, colours, search in a tag | done |
| Knowledge | Bookmarks | done |
| Knowledge | Properties panel | partly: a note without a creation time in its text shows the one of its file, except on Linux, where a save makes a new file, and never the one of the server, so a note that came by sync shows when it arrived; the members have names only once the app reached the server; as before, two computers that edit a note offline both write its last edited time, so sync asks which one to keep; not tried on macOS |
| Knowledge | Databases: table, board, calendar, gallery | done: all four views, the peek, new ones from a preset and row templates |
| Knowledge | Tasks: lists, today, quick add, detail, calendar, badge | done |
| Knowledge | Reminders and notifications | reminders, also of vaults that are not open, for up to two days after they were last open; snooze, the daily digest and a test message; sound and the permission of the system only on macOS; not tried on macOS |
| Knowledge | Daily notes, with their folder, name and template in the settings | done |
| Knowledge | Templates: new note, insert, manage | done |
| Knowledge | Templates: own values | done |
| Knowledge | Note history: on this computer and on the server | done |
| Knowledge | Files that were deleted only on the server | done |
| Extensions | Themes, fonts, accent | done |
| Extensions | Plugins: find, turn on and off, permissions, failures shown | done |
| Extensions | Plugins: code blocks in notes, views in tabs and sidebars, commands, dialogs, notices, settings, suggestions while typing, renaming files with the links to them, deleting files | done |
| Extensions | Plugins: their own menus, status bar, ribbon icons as commands, web requests, secrets, data kept on the device, drag and drop inside a view | done |
| Extensions | Plugins: items in the menu of files and in the menu of a note's text | done |
| Extensions | Plugins: popups, hints and lists that they put over the window | done |
| Extensions | Plugins: bookmarks, times of files that they write, drag and drop between views | done |
| Extensions | Plugins: notifications of the system | title and text; sound and the permission of the system only on macOS; no icon; not tried on macOS |
| Extensions | Plugins made with `definePlugin`: commands, settings, items in the menus of files and notes, inline Markdown rules that show a text, types of callouts | done in notes, in exported HTML and PDF, and in public pages; the rules need `vault:read` |
| Extensions | Plugins made with `definePlugin`: views in tabs, sidebars and dialogs, sidebar items as commands, status bar items, items in the menu of tabs | done; a color is typed, with a swatch beside it, `openMarkdownTab` is missing, notifications show no icon of their own, and an icon that the app does not have is left out or shown as a puzzle piece |
| Extensions | Plugins made with `definePlugin`: folds | done; they need `vault:read`, the placeholder is always `…`, notes over 1 MB have none, and one that was closed opens again with its note |
| Extensions | Plugins made with `definePlugin`: `semantic` rules | done; an image shows its `alt` text, code has no syntax colors, and a part that shows something else does not wrap |
| Extensions | Plugins: install, update and remove from the marketplace | done |
| Extensions | Marketplace: registry, search, details, themes, block list | done |
| Account | Login and registration in the browser, password reset | done |
| Account | Name, photo and email of the account, and confirming the email | done; the People page shows the photos of the others; not tried on macOS |
| Account | List of devices, signing them out, changing the password | done |
| Account | Vault sync, conflicts, logs | done |
| Account | Notes that a person may only view are read-only, with the reason (new in Pitaya) | done; not tried on macOS |
| Account | Vaults of the account that are not on this computer: download, leave, delete on the server | done; one with a password of its own is joined from an empty vault; not tried on macOS |
| Account | Invitations: the received ones, and accepting or declining one by its link | done; the server declines only by the link, and lists them only for a confirmed email address; a vault that is on this computer already syncs again by itself after someone is invited again; not tried on macOS |
| Account | A vault whose folder moved, and the end of its sync | done; the id in `vault.json` tells whether a folder is the same vault |
| Account | A server of one's own, and an account without a plan | done, without the old editor for the `.env` file of a server |
| Account | Encryption: recovery key, vault key, keychain | done |
| Account | Live collaboration | done; a computer that reaches the internet only through an HTTP proxy syncs its notes as files; words that someone deleted can come back when the computer that sends the file crashes right after; the photos of the others do not show; not tried on macOS |
| Account | Comments and mentions | done, with notifications for mentions and replies in comments; mentions in the text of notes notify nobody; not tried on macOS |
| Account | Sharing: members, invites, groups, access | done; one invitation opens up to 50 notes and folders to a guest; when notes with different names move between a restricted folder and an open one that trade places, the rule stays at the old name if an editor made the move, and no manager hears of it; tried with the real server, not on macOS |
| Account | Public links | done; the computer that uploads a change also brings the page up to date, and the phone app only when a person asks for it with "Update page", so its changes wait for that or for the next one from a computer; "Update page" publishes the note as the phone has it, so a phone that has not received the newest version yet puts an older text on the page until the next update; the link of another person opens in the app with "Open Public Note…", without SVG pictures; a page has the texts and callouts of the plugins that run on the computer that updates it, so the page loses them when another one without the plugin does; a page waits until a person updates it when it lacks a version from another computer for a minute, or one from while the app was closed, so two people who edit a public note within seconds of each other are asked too; a page also waits when its author left the vault or its note went into a folder with limited access, and every computer asks for itself; when a restricted folder gets another name on one computer, someone who does not manage the vault is still asked about its public notes on another one; a page that ended because its note left such a folder while the app was closed is told at the next start, with the old name of the note; the server keeps one time for a page and its name, so a page that waits looks up to date after its note is renamed and the app restarts; pictures used many times are kept in memory more than once, and a failing log is reported every few seconds; not tried on macOS |
| Account | Team templates | partly: note templates and databases for the members or one group. A shared database changes only when its owner shares it again. Templates of the marketplace or of a link can be used, from the server of the vault. A template is published by link or in the marketplace after the user saw what leaves the vault, and changes only when the user publishes it again; not tried on macOS |
| Exchange | Import from Obsidian | done, with the colors and fonts of its themes and the Style Settings options that change something here; the layout and images of a theme and CSS snippets do not come along; its plugins come turned off, and 88 of the 100 most used start |
| Exchange | Export: HTML, PDF, CSV | done |
| App | Settings | done. Notes always save by themselves, so "Auto-save" is left out |
| App | A file with the errors of the app, without private words (new in Pitaya) | done: Help > Show Error Log. Nothing is sent anywhere |
| App | Screen readers | partly: buttons, lists and fields have roles and names, and the text of a note is told with the caret and the selection, in the editor and in the reading view. Headings, links, tasks and tables are told as what they are, except in the line or the table with the caret, which is told as the text that shows. While editing, only links and tables on the screen are. About 2 KB before the caret and 8 KB after it go at first, and more when the reader asks to see what it reads. Orca looks only once how long the text is, so it stops after the 8 KB. Orca also does not say the level of a heading, because AccessKit does not pass it on. Messages in the corner and above a note are said as they come up, and so are "Saved" after Save and that sync stopped or works again. So are the selected row of a search and how much was found, the match in a note, and who comes to a note that several people edit and who leaves it. A PDF tells which page shows and gives the lines of each page on the screen as paragraphs, without the caret or the selection; a PDF that is only a picture has no text. A drawing or a Mermaid diagram in a note is told in its place with its title or `accTitle` and its words, row by row; with the caret inside it, its source is told. The drawing board is a list with every shape, its text and where an arrow leads, and a reader can select them one by one; it tells the selected ones and the tool. The views, dialogs and blocks of plugins tell their text, headings, pictures, buttons and links in the order of the document, also what is scrolled out of sight, and a reader can press them; their fields and switches have only the name that the plugin gives them, what they show around them is not tied to them, and neither the focused button nor a change is told. Lists and tables are told as plain text. Tried with Orca on Linux, not with VoiceOver or Narrator |
| App | Updates: check, download, signed install | partly: a build needs the repository and the key of the releases, which do not exist yet, and no real update was installed on a Mac or on Windows |
| App | Installers for macOS, Windows and Linux | partly: scripts for macOS, which never ran on a Mac, for Linux on x64, and for Windows on x64, whose installer was only tried in Wine and without the app ([release](release.md)) |
| App | Release: a sandbox for the process that reads PDF files, on macOS, Windows and Linux | partly: on Linux the kernel keeps it from files, the network and other programs, and a PDF file stays closed where that fails. On macOS and Windows it only ends with its pipe and has limits |
| App | Release: all licences of others, from [THIRD_PARTY.md](../THIRD_PARTY.md) and from the packages, shown in the app | done: Help > Licenses of a packaged app |

## Notes on formulas

The `formula` crate draws them with `ratex`, a version of KaTeX in Rust, and makes shapes, so that no
other part needs the fonts. Some spaces are a little wider or narrower than in KaTeX. Chemistry in
`\ce` works, which the old app did not have. What the fonts of KaTeX lack, such as Chinese, comes
from one font of the system. When that lacks a character too, the source shows, as for a formula with
an error. Older versions of `ratex-parser` than 0.1.11 let a formula end the app.

In notes `formula_ui` draws them as an extension. A block inside of a quote leaves out the bar of the
quote, as diagrams do, and one next to the marker of a list the marker. A formula wider than the text gets smaller, where the old app let it scroll.

A formula that is too large shows its source, and so do those after the first few thousand in one
exported file. In exported HTML a formula is a picture: a selection that is copied leaves it out.

## Notes on Mermaid and drawings

Both show in notes, through `diagram_ui`, and in exported HTML and PDF. There a diagram that cannot be
drawn shows its source and a drawing its name. Links inside of either work when they lead to `http`,
`https` or `mailto`; those to notes lead nowhere. All of one file
get 30 seconds and 128 MB of SVG together, and one drawing shows 100 MB of pictures at most, in notes
too. Not done: the font of the page in exported ones, scrolling
in a wide formula, red for a formula with an error, and a formula that is copied from HTML as text.

- **Mermaid.** The `mermaid` crate draws with `merman`, a version of Mermaid in Rust. Colors and the
  font come from the theme, and `gpui` measures the text. The feature `parity-svg` has to stay on:
  without it labels with formatting, links and architecture diagrams fail. Its features `layout-elk`
  and `layout-mermaid-legacy` bring in code under EPL-2.0 and stay off, so `flowchart-elk` shows an
  error. A diagram that asks for the layout `elk` gets the usual one. Math between `$$`
  works in flowcharts and sequence diagrams, as in Mermaid, and the crate `formula` draws it:
  `merman` sees one character that is as wide as the formula, and its shapes come over that place
  at the end. The feature `math` of `merman` stays off, because it fails in sequence diagrams and
  brings in more packages. In a diagram with a `wrappingWidth` smaller than the usual one, words can
  still end up over a high formula. A picture reaches nothing outside of itself: `sealed.rs` takes out every address,
  because what draws SVG would open the files that a picture names. C4 diagrams have their own
  colors, as in Mermaid. The addresses of links come next to the picture, each with its place, and
  go through `Workspace::open_link` on a click, so the rules are those of links in the text of the
  note. A tab keeps the number of its diagram among those of the note and follows it by its text
  when others come before it. When its text and its place change at once, the tab can show another
  diagram of the note. Where it was looking, and how large, is lost when the app closes. A link that
  is only text, without a shape, is not found. When the text changes, the work on the diagram before
  it is cancelled.
- **Drawings.** A drawing is a code block with the language `pitaya-draw` in the note itself. It holds
  one JSON document: `schema` is `pitaya.drawing`, `version` is 1, `engine` is `excalidraw`, then
  `id`, `title`, `updatedAt` and `scene`, which is an Excalidraw file of version 2. The app replaced
  the content of the block with the same `id` when the drawing changed. Older notes say `cortex-draw`
  and `cortex.drawing`: these drawings work the same and keep their names, also after a change. The
  `drawing` crate reads it and makes SVG that looks drawn by hand like in Excalidraw, but not line by line the same. The fonts
  of Excalidraw are not in the app, so text takes a similar font of the system. Freehand lines have
  one width. Pages from the web show as a box.
- **Drawing board.** `DrawingBoard` in `diagram_ui` changes a drawing in a tab, one for each note.
  Each finished change goes into the text of the note at once, and rewrites only the elements that
  changed: the others, also those that the app does not know, stay to the letter. When the block
  changed elsewhere in the meantime, the two changes are joined by element. The board has its own
  undo, which a change from elsewhere empties. Copies are on the clipboard in the format of
  Excalidraw, so they go both ways. An arrow that is drawn here aims at the center of its shapes
  (`focus` is 0). One from Excalidraw with another `focus` moves along without a new aim. An arrow
  with right angles finds its way around its two shapes, and takes a new way when one of them moves.
  Pulling the middle of a part moves that part, which then stays there until a double click on its
  middle. This is kept in the fields of Excalidraw (`elbowed`, `fixedSegments`, `fixedPoint`). The
  way can differ from the one that Excalidraw finds, and an arrow from there keeps its way until it
  or one of its shapes changes. New pictures come from a paste, a drop or the toolbar. One with a side
  of more than 1440 pixels gets smaller, and one that still has more than 4 MB is refused, as in
  Excalidraw, because all of it goes into the text of the note. The file of a picture leaves the
  note with the last image that shows it, and going back brings it in again. A link of an element
  opens on a click on its mark, by the rules of links in the text. Cutting a frame takes what is
  inside along, and text that is being written stays when its shape is deleted elsewhere. A line
  gets a corner by pulling the middle of one of its parts, and loses it from the menu; one that was
  turned gets its new place in its points, with the angle 0. Text on an arrow is at its middle, as
  in Excalidraw. When elements get in line, an arrow between two of them follows, and with a frame
  among them nothing moves. A frame gets a name by a double click on the one that it has, with Enter
  or from the menu. One without text shows "Frame". One that is wider than its frame is cut off,
  without the "…" of Excalidraw. A
  double click on a picture, Enter, "Crop" or the menu shows the whole of it behind the part that
  shows. The sides of that part can be pulled, and it can be dragged to another place on the picture.
  The file stays whole in the note, as in Excalidraw. Exports and public pages get only the pixels
  that show, and a gray area when the file cannot be read or when its orientation leaves open which
  part was meant. What a frame cuts off from a picture still goes along, and a cropped GIF no longer
  moves there. A template keeps whole pictures, so that its drawings can be changed, and the dialog
  that publishes it says so. Text has the three fonts that Excalidraw offers,
  also text in a shape that is selected. An SVG picture is drawn anew from its shapes, with words as
  shapes too, so nothing else in it is used: no script, address, font or style sheet. The file stays
  as it is in the note. It is a gray area when it cannot be read, when it would take too much
  memory, when another SVG is inside, and, in exports and public pages, when it is cropped, because
  a shape would tell what was cut off. The title changes with a click on it in the window over the
  note, or with "Rename Drawing" in the menu of the board.
