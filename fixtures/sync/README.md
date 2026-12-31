# Sync fixtures

The Rust and TypeScript sync clients check that they read each other's data with these files. All
keys in them are generated for the tests.

| File | Written by | Read by |
| --- | --- | --- |
| `typescript/account.json` | the TypeScript client, before Rust took over the account | `cargo test -p sync_client` |
| `typescript/keys.json` | the same | `cargo test -p sync`, `rustFixtures.test.ts` |
| `typescript/live.json` | `packages/collab/src/rustFixtures.test.ts`, from the TypeScript code | `cargo test -p collab` |
| `typescript/*.json`, the others | the `rustFixtures.test.ts` files, from the TypeScript code | `cargo test -p sync -p merge` |
| `rust.json` | `cargo run -p sync --example seal_fixtures` | the `rustFixtures.test.ts` files |
| `rust-live.json` | `cargo run -p collab --example live_fixture` | `packages/collab/src/rustFixtures.test.ts` |

`account.json` holds whole conversations with a server: the TypeScript client writes the requests it
sends, and the Rust client must send the same ones for the same answers. Fields that hold a new key or
nonce differ, so the test opens them instead. No TypeScript writes `account.json` and `keys.json`
again: they stay as they are and prove that Rust still reads what older apps left on a server.

Both clients must give the same result for every case. When one of them is wrong, fix it in both.

Vitest fails when the TypeScript code stops producing the committed files. After an intended change,
rewrite them with `bun run test -- rustFixtures -u`.

`cargo test -p merge -- --ignored` compares both merges on random edits and random conflict markers.
It runs `merge-oracle.ts` with Bun.
