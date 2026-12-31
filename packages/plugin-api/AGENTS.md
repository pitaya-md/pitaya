# @pitaya.md/api

## Public Contract

- This package is the zero-dependency public TypeScript contract imported by plugin authors. Do not
  add React, DOM, CodeMirror, Electron, Node, or runtime package imports here. The only runtime values
  are `definePlugin` (identity) and `PLUGIN_PERMISSIONS`.
- A plugin is one `export default definePlugin({ manifest, settings, contributes, activation,
  activate, load })` object. There is no plugin class and no imperative register wrappers.
- `contributes` is static data (commands, views, sidebar items, status bar items, context menu
  items, markdown rules, property types, fold providers, editor extensions). Hosts register it
  without running plugin code. Command `run`, view `render/reduce/onAction`, and `activate` run on
  first use; `load: () => import("./impl")` resolves missing handlers lazily (type the module with
  `satisfies PluginImplementation`). `activation: "startup"` activates at enable.
- `definePlugin` infers setting keys, command ids, and view ids into `PluginContext`; status bar and
  context menu items reference command ids, sidebar items reference view ids, and `when` accepts
  boolean setting keys only. Keep new contribution kinds typed the same way.
- Settings are one schema record with defaults (`settings: { key: { type, label, default } }`).
  The host renders the settings page and applies defaults in `ctx.settings.get`.
- `ViewDescriptor` is a discriminated union of declarative host-rendered nodes. Do not add free
  `className`, inline style, arbitrary DOM, component, or event-handler escape hatches. Views run
  effects through `onAction(ctx, action, payload, state)`.
- Plugin UI must stay portable across desktop and mobile hosts. Icons are string names.

## Names and Comments

- The comments of this package are the public reference. The docs site generates it from them, and
  nobody writes it by hand. When the reference is wrong, fix the comment here.
- Every exported name has a comment and a `@category`, and every field of an interface has a comment,
  except the `type` that tells view nodes apart. This package is the exception to the rule of few
  comments.
- Give every group of functions and every object with fields a named, exported interface. Functions
  inside an inline object type lose their signature in the reference.
- A comment says what the function does, the permission it needs, and what comes back when there is
  nothing or it fails. Check it against `packages/plugin-guest/src/pitaya` and
  `crates/plugin_host/src/bridge.rs`, not against other docs. Say so when the desktop app does not do
  it yet.
- Mark what authors should not use with `@internal`. It stays exported and leaves the reference.

## Permissions

- Contributions need no permission: declaring them is the grant. The exception is Markdown rules that
  read the text of notes (`inline`, `semantic`, `preprocessors`, `processors`), which need
  `vault:read`. Runtime host APIs on the
  context (vault, editor read/write, workspace tabs, theme, bookmarks, data, notifications) require
  `manifest.permissions`, defined once in `PLUGIN_PERMISSIONS`. Do not reintroduce a parallel
  capability union, validation array, or requirements map.
- Plugins do not get a standalone hotkeys API. `defaultHotkey` on a command is mirrored into
  hotkeys and Vim by the host.
- `ctx.bookmarks` exposes vault-relative Markdown paths only; `ctx.data` is plugin-scoped storage.
- Notifications use the `notifications` permission; plugins never request OS permission directly.

## Markdown

- `contributes.markdown.inline` and `.semantic` are the portable path for Live Preview, Reading
  View, and export. `preprocessors` and `processors` are limited to `reading-view` and `export`.
- Semantic output remains validated portable nodes only.
