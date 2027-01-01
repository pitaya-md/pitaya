# @pitaya/plugin-guest

## Plugin Guest

The JavaScript that runs next to a plugin inside its own Hermes runtime: the DOM, the web globals,
the `obsidian` module, `@pitaya.md/api`, and the Node modules that need no operating system.
`crates/plugin_host` runs it. There are two bundles, and each build of the app has the one of its device:

- `src/index.ts` is for computers and has everything.
- `src/phone.ts` is for phones and tablets. It runs Pitaya plugins only, with the globals of the web
  and no document, no Obsidian and no Node. `src/pitaya/data-surface.ts` hands over views, dialogs and
  status items as data, and the app draws them. What `phone.ts` imports grows every install of the
  mobile app, so look at the size that `scripts/build.ts` prints.

Rules for both:

- `src/host.ts` is the whole contract with the host. `crates/plugin_host/src/protocol.rs` is its
  other half, so change both together. Nothing else here may assume a Rust host.
- The guest has no authority. Permissions and path rules live in `crates/plugin_host/src/bridge.rs`,
  because plugin code can reach everything in this package.
- An API that is missing throws or reports by its name: `missingApi`, `missingValue` and
  `reportMissing` in `src/missing.ts`. Never return success for work that is not done. An API that
  accepts a call without effect reports it too.
- The sources for the Obsidian API are its public type definitions, its public documentation, and
  the code of published plugins that call it. A member known only from plugins does what those calls
  need and no more. Our own members of those classes start with `$`, and the CSS class names on drawn
  elements follow the same sources. Never read, decompile or copy code from the Obsidian
  application, and never copy a plugin's own code into ours.
- Node's file functions reach the vault and nothing else. A file outside of it reads as absent, and
  `os.homedir` answers the root, because the folder of the user is not for plugins to know.
- Each plugin has a runtime of its own. `app.plugins` names the other enabled plugins and nothing
  more: their instances, data and secrets stay out of reach.
- A worker is the same bundle as its plugin in a runtime of its own, without a document or an `obsidian` module.
  `src/web/scope.ts` holds what windows and workers share. Values cross runtimes only as the bytes
  that `src/web/clone.ts` writes, and IndexedDB stores the same form.
- Formatting in `src/obsidian/formatting.ts` is one set of edits for the methods of `Editor` and for
  the ids of Obsidian's editor commands. Add a command there once.
- Core plugins, hotkeys, folds and property types that belong to the user's settings read as absent
  and are reported, because the host does not share those settings.
- Node state lives here, not in the host. A change records an operation in `src/dom/mutations.ts`
  and `HostClient.flush` sends the batch. `HostClient.emit` flushes before a message that names a
  node. Comments and detached nodes have no host id.
- Public DOM members are accessors of the prototype, because sanitizers and Svelte read them from
  there. Internal state starts with `$`.
- Classes that plugins extend are wrapped with `callable`, because plugins compiled to ES5 call
  their base class without `new`.
- Hermes has no `Intl`, `structuredClone`, `console`, timers or streams. `scripts/build.ts` writes
  `intl.js` apart from `guest.js`, so an engine with its own `Intl` can leave it out. Heavy modules
  load on first use through `src/lazy.ts`.
- Hermes has no WebAssembly either. `src/web/webassembly` turns each function of a module into
  JavaScript when it is first called. A 64-bit integer is two halves, `low` and `high`. A function with
  an instruction we do not translate throws a `CompileError` when it is called, and
  `WebAssembly.validate` refuses its module.
- A script element runs its text or a blob URL. Nothing from the internet runs that way, and markup
  never starts a script.
- `src/generated/names.ts` lists every documented name, so that an unknown one is reported. Run
  `bun run generate` after an update of the `obsidian` package.

## Checks

```bash
bunx tsc -b packages/plugin-guest
cargo test -p plugin_host
cargo build -p obsidian_corpus && ./target/debug/obsidian_corpus
```

The corpus runner needs `bun tools/obsidian-corpus/scripts/download.ts` once. Plugin bundles stay in
its ignored cache and only ever run inside Hermes.
