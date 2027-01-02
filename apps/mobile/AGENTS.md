# apps/mobile

Expo (SDK 58) React Native app over the Rust core. All of its TypeScript is here: only the plugin API
comes from `packages`. Read the root `AGENTS.md` first. Mobile is outside the default CI gate; validate
with `bun run check:mobile`, `bun run test:mobile`, and `bun run doctor:mobile` for React changes.

- Read the versioned Expo docs (https://docs.expo.dev/versions/v58.0.0/) before changing Expo APIs.
- The app needs a development build (`expo-dev-client`): native crypto, bookmarks, and PDF text live
  in `modules/pitaya-native`. Build with `bun run --cwd apps/mobile ios -- --device` or `android`,
  then `bun run dev:mobile`. Expo Go runs JS fallbacks only and is not the performance reference.
  `ios/` and `android/` are generated and ignored.
- A build compiles the Rust core, so it needs `rustup`, and the build script adds the targets.

## Structure

```
src/app/          Expo Router routes only; each screen re-exports a feature screen
src/bootstrap/    mobileHost (one-time init), commands
src/features/     feature modules (home, files, note, search, today, sync, settings, plugins, …)
src/components/ui shared native primitives (Symbol, Form, dialogs, NativeMenu, MarkdownBlock)
src/platform/     the one way to the core and the system, one `xxxApi` per domain, types in interfaces/
src/stores/       Zustand stores that more than one feature reads
src/notes/        NoteCache, edits of a note, frontmatter, outline
src/vault/        index of the files, state files, identity and registry of vaults
src/sync/         where sync goes and what it leaves out
src/commands/     command registry and hotkeys
src/runtime/      what starts and follows the open vault
src/markdown/     Markdown to sanitized HTML, for previews and public notes
src/theme/        built-in themes of the core and what native screens draw with
```

Naming: PascalCase components, camelCase modules, `useX` hooks, no `mobile-` file prefixes.
`initializeMobileHost()` runs once at module scope of `app/_layout.tsx`.

## Rust Core

- `modules/pitaya-core` is the only way to the Rust core: `crates/mobile_core` over UniFFI, one Expo
  module per system. What the core already does is never written again in TypeScript, Swift or Kotlin.
- Screens call `src/platform`, never the module. The module is missing in Expo Go, where no vault
  opens.
- After a change to what the crate exports, run `modules/pitaya-core/build-core.sh bindings` and commit
  the generated Swift and Kotlin. Nobody edits them. Both systems get each new function in one change.
- `Server` of the core, one per address, holds the account, the session, and the keys. Only Rust renews
  a session, so two callers never spend one refresh token. It asks the module for the keychain:
  Keychain Services on iOS; on Android files sealed by an `AndroidKeyStore` key, outside of backups.
  Errors arrive with a `Problem` as their `code`; texts for the person belong to the screens.
- The Kotlin file of `rustls-platform-verifier` is a copy of the version in `Cargo.lock`, because the
  crate ships it outside of Maven Central. The build stops when the two versions differ.
- Android reads the lists of revoked certificates over HTTP, and refuses a certificate whose list it cannot
  read. `network_security_config.xml`, a copy from the same crate, allows HTTP to the servers of these
  lists and to no other. Its last block, `c.lencr.org`, is ours: keep it when you copy the file again, so
  that an installed app accepts new issuers of Let's Encrypt. `app.config.ts` uses the file for
  `APP_VARIANT=production`; other builds allow HTTP everywhere, for servers on the machine of a developer.

## UI Rules

- iPhone and Android ship together from one codebase. A feature is done when it works on both, with
  the same places, names, and order of actions.
- iOS is as native as it can be: SwiftUI through `@expo/ui/swift-ui`, `Stack.Toolbar`, `NativeTabs`,
  native menus and sheets. Never hand-draw there what the system offers.
- Android uses the system where the person feels it: back gesture, keyboard, text selection, share,
  permissions, pickers of files and photos, and accessibility. Everything else that is visible
  (buttons, menus, sheets, tab bar, switches, rows) is our own component in the style of the iPhone,
  not Material. New screens do not add Jetpack Compose or Material controls.
- The shared components live in `src/components/ui`, one name for both systems: `X.ios.tsx` wraps the
  native control and `X.android.tsx` draws ours. Screens import `X` and never choose a system for
  looks. A component that two features need moves there.
- Glass on Android is a flat, opaque fill with one soft shadow, and a hairline around menus. It has no
  gradient, shine or blur.
- The buttons that float over a screen are ours on both systems: one flat shape and one color.
- Icons are the coolicons of `crates/icons`, with the same names and drawings as on the desktop. Use
  an SF Symbol only inside a native iOS control that takes nothing else (toolbar, menu, tab bar).
- Never hide an action: a control that only an icon names has an `accessibilityLabel`, and touch
  targets are at least 44 points.
- `@expo/ui/swift-ui*` imports only in `*.ios.tsx`, Compose only in `*.android.tsx`, with a base
  `X.tsx` stub and a shared `xTypes.ts`.
- SwiftUI elements live inside a `Host`; RN content inside SwiftUI/Compose goes in
  `RNHostView matchContents`. One `Host` per screen or control group — never per list row, never a
  `Form` inside a `ScrollView`. Never pass SwiftUI/Compose elements to `ListItem` leading/trailing.
- `lucide-react-native` is only for plugin icons.
- Static lists and settings use `components/ui/Form`; large collections stay on
  `FlatList`/`SectionList`.
- Item actions are native context menus (`Link.Menu`) on iOS and our menu on Android;
  confirmations use `Alert.alert` or `ConfirmDialog`.
- The tabs are Notes (the start), Today, Tags, and Search. Folders and bookmarks are pushed screens
  that open from the start; databases have their own section there, apart from folders.
  There is no drawer: a new place needs a row on the start screen or an action in search.
- Every screen has a native title; never show UUIDs, logical `/mobile-vaults/...` paths, or
  provider URIs. Let Expo Router own safe areas (no `SafeAreaView` for route chrome).
- Colors come only from `useMobileColors()`. Do not import Electron, Node, or DOM APIs
  in native screens.
- Sheets use the native header (`features/navigation/sheetPresentation.ts`); multi-step sheets are
  folder routes with their own `Stack`.

## Startup

- `AppGate` renders startup state from `useMobileRuntime`, which runs `bootstrapApp()` and
  `openLastVault()`. If no vault opens, `Stack.Protected` shows the `/start` stack; a vault that needs
  folder access again is listed as "Needs access", not an error. The vault opens only after the last
  question of that start, including the look of the first vault.
- `useMobileRuntime` starts `startAppRuntime` and everything else that follows the vault, and
  calls `flushPendingWrites()` when the app goes to the background.

## Note Editor

Notes are edited and read in the text view of the system (`PitayaNoteField` in `modules/pitaya-core`),
which shows the Markdown itself.

- `OpenNote` of `mobile_core` has the text, its look, the commands, undo, and search. No letter goes
  through JavaScript. The view applies what the core answers and never decides how a part looks.
- Each screen of a note has its own `NoteEditor`, which stays as it is behind a sheet. `FieldNote` holds
  the native text until `release()`, because on leaving a screen its view goes away first.
- `openNote.ts` lets only one screen have a note open. `noteFieldText.ts` gives the note what was typed
  before the view takes a newer text. Joining two texts is the work of the note session.
- `noteEditors` is the way in for other screens: commands go to the editor in front, and
  `whenInFront` waits for a note that is about to open.
- `noteCommands.ts` is the only list of the commands of a note, for the palette and the keys of a
  keyboard.
- Commits are debounced (750 ms) and flushed before a plugin reads a file, document switches, and hide.
- Live editing with others is in the core too. The app only tells it who the person is.

- What stands above the text (title, people, properties) is a child of `NoteField` and scrolls with it.
  React Native does not know of that scroll: a menu that opens from there reads `ScrolledBy`, and a
  `Pressable` there takes `SCROLLED_PRESS`.
- The buttons around a note leave while somebody writes or scrolls down, and come back on the way up
  (`useQuietControls`). They never hide from a screen reader.
- A menu above the keyboard is a part of the screen on Android. A `Modal` is another window, and the
  keyboard closes for it.

## Web Pages

- No WebView of ours stops a page from going to another address, and any page in it can call the app.
  Every `"use dom"` page that shows links calls `openLinksOutside`.

## Themes

- The core resolves every theme with the rules of the desktop (`theme`, `theme_settings`): both variants
  with the options, accent, fonts and sizes of the vault. `features/themes/themeStore` holds its answer.
  Native screens and the Markdown WebViews all read it; nothing else picks a
  theme or a color scheme, and TypeScript never parses theme CSS or a theme manifest.
- `crates/mobile_core/src/themes.rs` says which token each color role of native screens has, glass
  included. A new role goes there. `src/theme/themeLook.ts` only gives glass its shapes.
- `src/theme/builtinThemes.json` is what the first launch and Expo Go show. The core writes it: run
  `UPDATE_THEMES=1 cargo test -p mobile_core themes` after a change to the built-in themes or the roles.
  Nobody edits it.
- A WebView gets the CSS of a community theme too, for rules that go beyond variables. `themeDom` puts
  the variables of the core over it, so both sides always agree.
- `restoreMobileTheme()` reads the last answer synchronously before the first render. Keep it until the
  vault's settings and themes are read, so startup never shows the built-in theme.
- Why a theme is not the one on screen shows in Appearance settings.

## Platform Adapter

- `src/platform/expo-platform.ts` only assembles domain objects (`xxxApi satisfies Platform["xxx"]`).
  Layering has no cycles: `errors/nativePlatform/mobile-vault-paths` → `appStorage` → `vaultRoots` →
  `pathResolver` (`routeStoragePath`) → domain files.
- Vaults use logical paths (`/mobile-vaults/<uuid>`); the adapter owns the map to the `file://`
  address of the folder. App-storage paths are classified before vault paths.
- The Rust core reads and writes every vault. `routeStoragePath` sends them to `askVault` in
  `coreVaults.ts`. The core puts what the person deletes in `.pitaya/trash` and keeps the earlier
  texts of a note, so nothing in TypeScript captures a version of a note that the core writes.
- `expo-file-system` only finds the address of a file for the system, such as one to share.
  `findEntry` finds it by its NFC name, so never build a vault path from `entry.name`. Android disks keep both
  spellings of a name: the NFC file wins and the other one is skipped with a warning.
- Pure rules (paths, hidden files, entry sorting, vault identity, registry, hashing) come from
  `utils/paths.ts`, `utils/hash.ts` and `vault/vaultFiles.ts`. The core makes the id of a vault;
  in app storage only `MobilePathNotFoundError` lets `readOrCreateVaultFile` make one.
- Internal vaults live in `Paths.document/Pitaya/Vaults/<name>` (relative path stored); external
  roots keep an iOS security-scoped bookmark.
- On Android the system picker gives a `content://` address. `deviceFolders.ts` turns it into a place on
  the disk and refuses a folder that has none, such as one of Google Drive. Folders outside the app
  need the permission to manage all files: ask only when the person opens such a folder, say why, and
  keep the vaults inside the app working without it. Without the permission Android hides some of the
  files instead of refusing, so `toCorePath` refuses such a vault.
- Watching is not recursive: vaults outside the app refresh on foreground (no polling), and writes emit
  synthetic watch events.
- The account, its keys, the server vaults and the invitations belong to the Rust core. Screens use
  `useAccount`, `useAccountServer` and `useServerVaults`, which call `modules/pitaya-core` through
  `askCore`; TypeScript never reads, stores or renews a session. What still runs in TypeScript, such
  as live editing, asks `platform/session.ts` for the access token, the device id and the vault key.
- The app sends nothing to a server before the person signs in. `pitaya://sign-in` returns to
  `+native-intent.tsx`. Never log a sign-in, account or invitation link, a token or a vault key.
- Sync runs in the Rust core, with the engine of the desktop and its `sync.db` in the vault.
  `platform/sync.ts` starts and stops it and turns what it tells into the `Platform["sync"]` events.
  Sync leaves a note alone while `noteCache` has text of it that is not on the disk, so every edit has
  to go through `noteCache`. The core waits while the app is in the background.
- Public notes and shared templates are sealed and opened in the Rust core, which also refuses what it
  cannot read: a stranger may have written it.
- The contract has only what the app calls. A method goes when its last caller goes.

## Plugins and Marketplace

- Plugins run in the Rust core (`phone_plugins` through `mobile_core`), each in its own Hermes with the
  permissions that the person agreed to. The app runs none of their code, and never decides what
  one may do. It tells the core the rules of the device: `plugins.allowCommunity` and what is blocked.
- `features/plugins/startPlugins.ts` follows the open vault, and `pluginQuestions.ts` answers what a
  plugin asks the app for. An answer that takes more than three seconds is a failure for the plugin.
- `pluginsStore.ts` holds what the core says about each plugin. A view arrives as data, and
  `PluginViewNodes` is the only native renderer of it.
- A plugin that is on and asks for something new does not run until the person agrees, and the app
  asks them. A refusal turns it off. Installing never turns a plugin on.
- The app calls `savePlugins` when it leaves the screen, because the system may end it then.
- The core keeps which plugins are on in `.pitaya/local.json`. TypeScript leaves those fields alone.
- The Marketplace is the crate `marketplace`, through `modules/pitaya-core`: lists, search, checks,
  installing and texts of refusals. TypeScript only asks it again after a change
  (`features/marketplace/marketplaceStore.ts`) and stops a plugin while its files change.
- No plugin starts before the blocked ones are read, and the
  code of a blocked one never runs. Its switch stays as it was.

## Stores and Runtimes

- Define the state first, keep actions in the store, and select narrow slices in components. No DOM or
  lifecycle side effects in a store: those belong in `src/runtime` and the `startX` of a feature.
- Stores do not import each other both ways. Read another one with `getState()` inside an action.
- Workspace: one list of tabs, each note once, in memory only. A tab of a Markdown note owns exactly one
  reference in `noteCache`; a PDF never has one. `getRecentFilePaths` is the only order of recent notes.

## Vault and Notes

- `vaultStore` owns one `VaultIndex`, which is patched and never rebuilt: watcher batches and every
  create, delete, rename, move and duplicate go through `applyFileChanges`. Read it with
  `getVaultIndex()`, `useFolderEntries` and `useVaultModifiedTimes`; `files` can lag. What follows the
  vault takes `VaultIndexDelta`s (`subscribeVaultIndexChanges`).
- `renameFile` and `moveFile` are the authority: they flush the note, then move its cache entry and tabs,
  and fail when the destination exists. Every change of vault uses `switchVault`.
- A new note is there when its file is written. What comes after may fail without undoing it.
- `noteCache` always holds the complete raw note. Text that is not on the disk wins until it is flushed;
  `write` only marks it, and flushes run one at a time for each path. Changes from outside are taken one
  at a time for each path, and only when the bytes changed.
- `mutateNote(path, transform)` is the only way to read and write a note outside the editor. The
  transform runs again when the text changed meanwhile.
- `stampNote` writes the creation time and who edited last. A failure never holds a save. Only what a
  person typed here sets `prepare`, so two people in one note do not stamp it in turns.
- `notes/frontmatter.ts` is the only YAML parser. It keeps unknown keys, comments, order, types and line
  endings, and finds the body under malformed YAML too.
- Small state files go through `getStateFile` (`vault/stateFile.ts`), which writes one at a time and
  replaces only the top-level keys that changed. Paths come from `VAULT_FILES`.
- `vault/vaultFiles.ts` creates a vault id only when the file is not found. A corrupt file throws.
- The order of names (`getFileNameSortKey`) has to equal the one of the crate `vault`.

## Sync Configuration

- `resolveSyncServerUrl(syncConfig)` is the only source of the active server. Sessions belong to one
  normalized address. Signing out stops sync for that server only, and a refused access never unlinks
  the vault.
- `sync/syncRules.ts` says what sync leaves out, equal to the crate `sync`: `fixtures/sync` checks both.
- Only the server refuses for a plan or for space; `syncStore.limit` says which.
- Members, groups, invites and presence come in one request (`membersStore.fetchPeople`), because the
  server takes few of them.

## Markdown to HTML

- `markdown/pipeline.ts` is for previews, versions, templates, plugin texts and public notes, never for
  the note screen. Load it with `import()` outside of a `"use dom"` page.
- The URL policy and `rehype-sanitize` stay after everything that makes HTML, so what `renderMarkdown`
  returns is safe to show. Inline `span` styles survive only inside `.katex`.
- KaTeX loads only for a note with a formula.

## Commands

- Ids are stable, such as `file.new`. A command that fails is logged by the registry, never thrown.
- Overrides of hotkeys live in `.pitaya/hotkeys.json` and survive while commands come and go.

## Shared Behavior

- Settings read and write the desktop schema keys; no mobile-only keys.
- File actions execute the `file.*` commands and `getFileEntryActions`; names use
  `validateEntryName`; folders use `useFolderEntries`.
- `openNote(path, { reuseActive? })` opens the tab and the screen; `retargetNoteRoutes` follows renames.
- Search runs in the core (`platform/search.ts`), which keeps the index of a vault up to date by
  itself: a search reads the notes that changed since the last one. `toCoreQuery` writes its query.
- Tags and links also come from the core (`platform/noteIndex.ts`). Screens read `useTagsStore`;
  `useNoteIndexStore` says for which vault they are ready.
- Everything about tasks is in the crate `tasks`, which the desktop uses too: lists, quick add, forms,
  changes of a line, reminders. `platform/tasks.ts` asks it, and `features/today` keeps what it said
  (`tasksStore.ts`), changes notes through `mutateNote` (`taskActions.ts`) and sets the notifications
  (`taskReminders.ts`). Screens never read a date or a line of a task themselves.
- Everything that needs the server is wrapped in `RequireAccount`; local features never require an
  account. `features/account/accountServer.ts` owns the server choice; linked vaults keep the server
  they were linked with.
- Everything about properties is in the crate `properties`, which the desktop uses too.
  `platform/properties.ts` asks it: a note comes with what its block shows, in order and in words, and an
  edit gives back the text of the note. `useNoteProperties` keeps them and writes through `mutateNote`.
  Screens never read a value or the schema of the vault themselves. The icon of a note is its property
  `icon`, when that is one emoji of the crate `emoji`, and never shows in the block.
- Everything about databases is in the same crate.
  `platform/databases.ts` asks it: a page comes with its rows filtered, sorted, grouped and in words,
  so screens never read a value, a filter or a date themselves. `features/database` keeps which folders
  are databases (`databasesStore.ts`), changes the note with the views through `mutateNote`
  (`databaseActions.ts`) and keeps it in step with renames (`startDatabases.ts`).
- Templates and daily notes are in the crate `templates`, which the desktop uses too. `platform/templates.ts`
  asks it, so screens never fill a value in themselves. `templatesStore.ts` keeps those of the vault and,
  only in memory, those of the team with their text. Read it again after each change.
- What other apps share goes to the disk before the app starts: `ShareActivity` copies it, outside of any
  vault, and only then opens the app. `features/capture` asks where it goes. An item leaves the disk only
  after its note is read back from the disk, or when the person discards it. That activity is open to every
  app, so names, types and addresses that come with an item are never trusted.
- Bookmarks, comments and earlier versions are kept by the core, which takes them along when a note moves
  and drops the bookmark of a deleted one. `platform/{bookmarks,comments,noteVersions}.ts` ask it, and
  `features/{bookmarks,comments}` keep only what the screens show. `startComments.ts` tells about answers
  and mentions that sync brings. The lines that differ between two texts come from `compareTexts`.
