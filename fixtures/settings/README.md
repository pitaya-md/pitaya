# Settings fixtures

The Rust and TypeScript apps read the same settings files. These files hold what both have to agree
on. The `rustFixtures.test.ts` files of `packages/settings` and `packages/commands` write them, and
`cargo test -p settings` reads them.

| File | Holds |
| --- | --- |
| `values.json` | every key with its default and the values it accepts, and how damaged files are read |
| `fields.json` | the fields of the settings window, and what searches find |
| `hotkeys.json` | shortcuts and overrides, and how they are read |

When one of the apps is wrong, fix it in both. After an intended change, rewrite the files with
`bun run test -- rustFixtures -u`.
