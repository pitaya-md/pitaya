# AGENTS.md

Guidance for coding agents (and humans) working in this repository. This file is the single source
of truth: `CLAUDE.md` files only import it, and Codex, Cursor, Copilot, Gemini CLI, Zed, and
others read `AGENTS.md` directly. Each package or app may add its own `AGENTS.md` with local rules;
read the nearest one before editing files there.

## Project

Pitaya is a local-first Markdown workspace: a Rust and GPUI desktop app
(the main target), an Expo mobile app, a web app (site, docs, account, sync server), and reusable TypeScript packages. Notes
are plain Markdown files in a user-owned vault folder; app state lives in `<vault>/.pitaya/`.

```
crates/           Rust desktop app and its libraries (docs/development/architecture.md)
apps/mobile       Expo React Native app (outside the default CI gate)
apps/web          TanStack Start site, docs, account pages, and sync server routes
packages/core     platform-neutral stores, NoteCache, vault index, indexing, runtimes, sync state
packages/platform platform interfaces + pure path/vault/sync rules shared by every adapter
packages/editor   CodeMirror 6 runtime, Live Preview, Reading View
packages/renderer sanitized Markdown → HTML pipeline (reading, export, callouts, math)
packages/ui       React primitives and design-system classes (desktop + web)
packages/commands command registry, hotkeys, Vim names
packages/properties  frontmatter, property schemas, databases query/view logic
packages/plugin-api  public `@pitaya.md/api` contract for community plugins
packages/plugin-host-core  portable plugin host and contribution store
packages/marketplace  install/update/uninstall, staging, extension sync
packages/sync-engine  sync worker (desktop utilityProcess, mobile JS thread)
packages/sync-api     fetch-only server client shared by desktop main, mobile, web
packages/…        search, settings, theme, tasks, comments, collab, import-export
tools/benchmarks  micro benchmarks of the TypeScript packages
docs/             contributor and community (plugin/theme author) docs
```

## Commands

```bash
bun install
cargo test --workspace     # Rust tests
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --check
bun run check              # Biome lint/format/imports (desktop scope); check:fix to apply
bun run typecheck          # TypeScript for desktop, its packages, plugins, benchmarks
bun run check:boundaries   # workspace dependency layers and cycles
bun run test               # all desktop-scoped Vitest projects
bun run check:mobile | test:mobile | doctor:mobile   # mobile gate
bun run check:web | test:web                         # web gate
```

Before handing off a change, run the gate for the area you touched (desktop: `check`,
`typecheck`, `check:boundaries`, `test`). No workflow runs by itself: a maintainer starts `CI` (the
desktop gate) and `Mobile and Web` by hand.

## Cloud Threads

- Cloud machines run Linux as root. Dependencies are already built in the target folder that
  `~/.cargo/config.toml` names. Do not set `CARGO_TARGET_DIR`, `RUSTFLAGS` or another linker, or
  Cargo builds them all again.
- While you work, stay with the crate you change: `cargo check -p <crate>`,
  `cargo clippy -p <crate> --all-targets -- -D warnings`, `scripts/test-linux.sh -p <crate>`.
- Before a handoff, run `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`
  and `scripts/test-linux.sh --changed` once. It tests the crates that the branch changed and those
  that depend on them, so it is also enough after a merge from the base. Do not repeat a run when no
  source changed since. After a failure, repeat only what failed: `scripts/test-linux.sh -p <crate>
  <whole name of the test>`.
- `scripts/test-linux.sh` alone tests the workspace. Leave that to changes of `Cargo.toml`,
  `Cargo.lock` or what many crates share.
- The script leaves out the tests in `scripts/linux-known-failures.txt`, which only pass on macOS.
  Remove a name when its test passes on Linux. Never add one to hide a regression.
- For Rust, `bun install --frozen-lockfile --filter @pitaya/plugin-guest` is enough. The TypeScript
  gate needs the full `bun install --frozen-lockfile`, which takes about two minutes.
- Only macOS validates `crates/native_ui/src/macos`, text shaping, the find pasteboard, native alerts,
  and shortcuts with Command. Say so in the pull request when you touch them.
- Make a build for a Mac only when the maintainer asks for one, because macOS minutes are expensive.
  Never offer it as a step of your own validation. Run the `Mac build` workflow with the branch as
  input and link the run: its page has the app to download. The app is the `preview` binary, which
  keeps its data and a test vault apart from an installed Pitaya. `scripts/try-mac.sh` does the same
  from a terminal.
- The `Linux build` workflow makes the same app as a package for Fedora, and `Windows build` as an
  installer for Windows. Run them only when the maintainer asks for a build.

## Golden Rules

- **Boundaries.** Respect package ownership and the layers enforced by `check:boundaries`. Shared
  logic goes in packages, not apps. Packages are consumed as source (`workspace:*`).
- **UI.** Use `@pitaya/ui` primitives instead of raw HTML controls or new local components.
  Primary actions use the default `Button`; neutral actions pick `secondary`, `outline`, or
  `ghost`. Neutral hover/selected states use `fill-quiet*` / `fill-selected` tokens. Primitives
  never use inline styles or business logic.
- **Platform.** UI and stores reach the OS only through `getPlatform()` from `@pitaya/platform`;
  never call IPC, `window.pitaya`, Node, or Expo APIs from shared code.
- **Commands.** Every app and plugin action is a `CommandEntry` in `@pitaya/commands`; the palette,
  hotkeys, native menus, context menus, slash menu, toolbar, and Vim execute the same ids. Never
  keep a separate command list for one surface.
- **Editor.** CodeMirror value imports stay behind the lazy runtime loader in `@pitaya/editor`.
  Frontmatter never enters CodeMirror; `@pitaya/properties` owns structured metadata.
- **Notes.** UI reads and writes notes only through `noteCache` (`@pitaya/core`); out-of-editor
  edits use `mutateNote`. Renames and moves go through `vaultStore`.
- **Notifications** go through `getPlatform().notifications`, never DOM toasts or browser APIs.
  Plugins must declare the `notifications` permission.
- **Secrets.** Tokens, keys, and the vault encryption key stay in the desktop main process or the
  OS keychain. Never log tokens or secrets.

## Code Style

- Biome owns formatting: tabs, 100-column lines, double quotes, no semicolons, organized imports.
- Self-documenting names (`openVault`, `activeFilePath`); add comments only for non-obvious
  constraints. Define types and interfaces before implementation.
- Background failures update a store error or emit a structured log; no empty `catch` blocks.
- Run independent awaits with `Promise.all`; bound vault-wide work with worker pools.

## Rust

- Name crates as Zed does: short, snake_case, no product prefix, root file `src/<crate>.rs`.
- Parse at the boundary into a type that cannot hold an invalid value. Do not re-validate inside.
- Libraries return `thiserror` enums. No `unwrap`, `todo!` or ignored `Result` outside tests.
- No `unsafe` unless the crate exists to wrap a native API.
- No compatibility layers inside the workspace. Change the API and every caller together.
- Add dependencies to the root `[workspace.dependencies]`, then inherit them.

## React

- Hoist static arrays, objects, and pure helpers out of components. Select narrow store slices.
- Initialize state synchronously with lazy `useState`; use `useSyncExternalStore` for external
  state; drive measurement-only styling through CSS variables instead of renders.
- Subscriptions that need the latest callback use `useEffectEvent` instead of re-subscribing.
- Render UI through named components, never `renderX()` helpers in JSX.
- Commit-on-blur fields use an uncontrolled input with `defaultValue` and a `key`; do not mirror
  props into state with effects.
- Rarely used surfaces are lazy and mount on first open; drags update the DOM and commit once.

## Vault Layout (`<vault>/.pitaya/`)

| Path | Purpose | Synced |
| --- | --- | --- |
| `vault.json` | vault id, name, creation time (identity; never regenerate an existing id) | no |
| `local.json` | device-local state (tag colors, search history, enabled plugins, UI state) | no |
| `sync.json` | sync config (`config`, with the person whose account syncs the vault) and preferences (`preferences`) | no |
| `app.json`, `hotkeys.json`, `workspace.json`, `bookmarks.json` | settings, overrides, layout, bookmarks | opt-in per toggle |
| `plugins.sync.json`, `themes.sync.json` | extension manifests | opt-in per toggle |
| `schema/properties.json`, `inbox.md`, `comments/` | property schema, task inbox, comment sidecars | always |
| `history/`, `plugins/`, `themes/`, `templates/`, `sync.db` | local history, extensions, templates, sync DB | no |
| `plugin-data/<id>/` | what a plugin keeps on this device: `storage.json` for its `localStorage`, `database.redb` for its `indexedDB`. It cannot be made again, and goes with the plugin | never |
| `memory/changes/`, `memory/suggestions/` | what agents changed and what they propose, one file each, only with agent memory on | not yet |
| `agent/threads/` | conversations with Pip, one file each, without the text that its tools took from notes | never |
| `cache/` | rebuildable caches (search index, notes index, database rows), and `rename.json` while a rename changes notes | never |
| `trash/`, `recovered/` | deleted notes, versions saved from an interrupted write | never |

Paths come from `VAULT_FILES` (`@pitaya/platform/utils`); sync policy from
`@pitaya/platform/sync-rules`, shared by the sync engine and the UI. There is no legacy layout
support; state files are written through the platform state-file engine (atomic, serialized).

## Sync Invariants

- The native watcher is the authority for disk changes; sync file events are state-only and never
  read, hash, or refresh notes. `sync.db` is the only source of note sync metadata.
- Vault paths are NFC everywhere, like the desktop's `VaultPath`. `normalizePath`, `joinPath`, and
  the sync rules normalize them, and each platform's file adapter reports disk names as NFC while
  still opening files whose name on disk is decomposed. Text that names a path (wikilinks,
  bookmarks, access rules) goes through `normalizeUnicode` before it is compared.
- The sync engine writes files atomically before updating `sync.db`; watcher echoes whose hash
  matches the stored hash never enqueue uploads.
- The engine logs what it originates; the frontend logs only its own lifecycle decisions.
- Entitlement checks happen only at workflow boundaries, never in watcher, queue, or save paths.
  Self-hosted sync never requires a Pitaya Cloud plan.

## Plugins and Themes

- Plugins export `definePlugin({ manifest, settings, contributes, activate, load })` from
  `@pitaya.md/api`. Hosts register contributions without running plugin code and activate lazily.
  Core views and settings use the same contribution store with owner `"core"`.
- Community plugins run in the editor realm without isolation (Obsidian model); safety is opt-in
  (`plugins.allowCommunity`, off by default), declared permissions, review, and scanning.
- Plugins and themes are vault-scoped (`.pitaya/plugins`, `.pitaya/themes`). Theme CSS is opaque
  browser CSS; only manifests are parsed.
- The CLI (pitaya-md/cli) and registry (pitaya-md/registry) mirror the plugin permission list,
  community loader, and theme manifest schema; change them together.

## Performance

- Measure before and after any performance change: `cargo run --release -p app_benchmarks` for the
  whole app and the relevant `cargo bench -p <crate>` or `bun run bench*` for a part of it. Keep only
  changes with a measured gain. Never edit sources while a build is running.
- Code that measures lives in `crates/app_benchmarks`, in `crates/pitaya/src/measure.rs`, which every
  installed app has, in the `benches/` of a crate, and in `tools/benchmarks/` for TypeScript.

## Tests and Docs

- Write tests for critical logic only: sync, data integrity, indexing, migrations, plugin loading,
  and security rules. Do not add per-component or snapshot tests to reach coverage.
- When you change a rule that an `AGENTS.md` states, update that file in the same change. Keep these
  files durable: rules and invariants, not change logs, measurements, or file inventories.
- Public user and plugin/theme author docs live only in `pitaya-md/docs`;
  contributor docs in `docs/development/`.
- Commits and pull request titles follow Conventional Commits. Branches are named
  `<type>/<short-description>`, never after a thread, a session, or an agent.
- Fill in every section of `.github/pull_request_template.md`. The rest of the contribution
  workflow is in `CONTRIBUTING.md`.
