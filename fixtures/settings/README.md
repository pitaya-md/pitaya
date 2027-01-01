# Settings fixtures

The settings files as every version of the app reads them. `cargo test -p settings` checks the crate
against them.

| File | Holds |
| --- | --- |
| `values.json` | every key with its default and the values it accepts, and how damaged files are read |
| `hotkeys.json` | shortcuts and overrides, and how they are read. The `rustFixtures.test.ts` file of `packages/commands` writes it: `bun run test -- rustFixtures -u` |
