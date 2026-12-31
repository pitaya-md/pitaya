# Roadmap

The way from the Cortex apps to one Pitaya on desktop and mobile. [Desktop parity](desktop-parity.md)
has the state of every desktop feature. This page has the order, and what has to be true before a
stage counts as finished.

## Where the apps are

- **Desktop** is Rust and GPUI. No TypeScript runs in it except the guest bundle of plugins, on Hermes.
- **Mobile** is React Native and still works as it did in Cortex. Its editor and its plugins run in a
  WebView, and sync and search are TypeScript. The Rust core is in the app, but no screen uses it yet.
- **Web** is unchanged and not part of this migration.

## Desktop

| Stage | Content | Finished when |
| --- | --- | --- |
| D1 Writing | find and replace, folding, reading view, `/` commands, completion, selection toolbar, images, Vim mode | the rows under "Writing" are done, except those of D5 |
| D2 Knowledge | tags, bookmarks, tasks, templates, daily notes, status bar | the panels answer within a frame in a vault of 50,000 notes |
| D3 Plugins | drawing the plugin DOM, the real host, turning plugins on, views, settings, blocks in notes | dataview, kanban, calendar and tasks work in the app on a real vault |
| D4 Account and sync | the sync engine, sign in, first sync, recovery key, conflicts, progress and log | the simulation loses no word, and two computers keep a vault equal for a week |
| D5 Rich content | properties panel, databases, note history, deleted notes, reminders, Mermaid, drawings, PDF | their rows are done |
| D6 Together | live collaboration, comments, sharing, invites, public links, team templates | two people edit one note, also with the mobile app |
| D7 Exchange and marketplace | import from Obsidian, export, marketplace for plugins and themes | a real Obsidian vault moves over with its links, attachments and plugins |
| D8 Release | onboarding, deep links, signed updates, installers for macOS, Windows and Linux, languages, accessibility with a real screen reader | a person installs, updates and uses it without help |

D1 to D4 run side by side. D5 needs D2. D6 needs D4. D8 starts when D4 is finished, so that people can
use early versions.

## Mobile

One app in React Native for iPhone and Android, over the same Rust core as the desktop. The note is
written in a native text view of each system, and the core decides how it looks. Each stage ships
alone, for both systems, and the app works after each of them. TypeScript that has a replacement is
deleted in the same stage.

| Stage | Content | Finished when |
| --- | --- | --- |
| M0 Proof | the editor of a note as a native text view, styled by the core | it runs on an iPhone, and typing in a large note is measured |
| M1 Base | the look of a note without GPUI (`note_style`), `mobile_core` over UniFFI and its Expo module | both systems build with it, and size is written down |
| M2 Account and vaults | sign in through the browser, vaults and their keys with `sync_client` and `sync` | a person signs in and opens a vault of the desktop on both systems |
| M3 Notes | `vault`, `notes_index`, `search`, `properties`, `templates` and `settings` in place of the stores in TypeScript | the fixtures that both sides read pass, and a large vault opens faster than before |
| M4 Sync | `sync_engine` in place of `packages/sync-engine` | phone and desktop keep a vault equal, and no old state is lost on update |
| M5 Themes | `css` and `theme` give the tokens of every native screen | one community theme looks alike on both apps |
| M6 Writing and reading | the note without a WebView, with `markdown` as its parser | typing and scrolling are measured on a real phone against the WebView, and it wins |
| M7 Plugins | `plugin_host` with the same guest bundle, its DOM drawn with native views | the corpus runner gives the numbers of the phone form factor in the app |

M6 carries the most risk. M0 has to be answered before it starts, and nothing before M6 waits for it.

## Later

Agent memory over MCP is in the app and off until the person turns it on ([rules](agent-memory.md)).
The assistant in the right sidebar comes next. It uses the same tools, with a model provider that the
person chooses.

## Decisions that a person has to make

- The name of the GitHub organization, the domain and a check of the trademark.
- The server: Pitaya talks to the Cortex server today. Own accounts need an own server or an agreement.
- Certificates for signing on macOS and Windows, and the developer accounts of the app stores.
