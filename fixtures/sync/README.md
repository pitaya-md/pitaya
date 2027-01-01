# Sync fixtures

What the TypeScript clients wrote before Rust took over. The Rust clients check with these files that
they still read and merge what older apps left on a server. All keys in them were generated for the
tests.

| File | Written by | Read by |
| --- | --- | --- |
| `typescript/account.json` | the TypeScript client, before Rust took over the account | `cargo test -p sync_client` |
| `typescript/keys.json` | the same | `cargo test -p sync` |
| `typescript/live.json` | the live editing of the phone, before its native editor | `cargo test -p collab` |
| `typescript/rules.json` | `packages/platform/src/__tests__/rustFixtures.test.ts`, which still runs | `cargo test -p sync` |
| `typescript/*.json`, the others | the TypeScript client, before Rust took over sync | `cargo test -p sync -p merge` |

`account.json` holds whole conversations with a server: the TypeScript client wrote the requests it
sent, and the Rust client must send the same ones for the same answers. Fields that hold a new key or
nonce differ, so the test opens them instead. Nothing writes these files again, except `rules.json`:
after an intended change, rewrite it with `bun run test -- rustFixtures -u`.
