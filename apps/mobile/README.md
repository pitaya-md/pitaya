# Pitaya Mobile

Expo SDK 58 app for the Pitaya native-first mobile shell.

## Commands

A build needs [Rust](https://rustup.rs) besides Xcode or the Android SDK, because the app holds the
core of `crates/mobile_core`. Build the plugin API once before the first bundle.

```bash
bun run --cwd packages/plugin-api build
bun run --cwd apps/mobile ios
bun run --cwd apps/mobile android
bun run --cwd apps/mobile lint
bun run --cwd apps/mobile typecheck
bun run --cwd apps/mobile test:unit
```

## Current Foundation

- Expo Router native tabs (Notes, Today, Folders, Search) with nested stacks.
- Real local vaults selected through the native folder picker.
- Logical mobile vault paths under `/mobile-vaults/<uuid>` mapped app-locally to provider URIs.
- `@expo/ui` controls for native SwiftUI on iOS and our own components in the same style on Android.
- Expo `Platform` adapter wired into `@pitaya/platform`.
- Notes in the text view of the system, over the Rust core.

Search, sync, marketplace, import/export, and community plugin discovery remain later phases.
