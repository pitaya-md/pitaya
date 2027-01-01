# AGENTS.md

`@pitaya/sync-api` is the fetch-only client for the parts of the Pitaya server that are not in Rust yet:
live editing, and what `apps/web` asks. Sign-in, account keys, vaults, members, public notes, shared
templates and sync belong to `crates/mobile_core`; the caller brings the access token through a `TokenProvider`.

## Ownership

- `client.ts`: `ApiClient` (optional `X-Device-ID`, one 401 refresh-and-retry through a
  `TokenProvider`), `normalizeServerUrl`, `withQuery`, `segment`
- `errors.ts`: `SyncError` with `kind`, `status`, generic `code`/`detail` parsed from the JSON body,
  and `blockCode` for subscription denials; `expectOk`, `subscriptionAccessMessage`
- `mappers.ts`: defensive snake_case → camelCase mappers over `unknown` payloads (accept bare arrays
  or `{ devices | vaults: [] }` wrappers; typed subscription `status`)
- `endpoints.ts`: sign-in requests that only `apps/web` uses, capabilities, vaults,
  invitation links, and, only for `apps/web`, devices and subscription status. Members, groups and
  invites of a vault are in `crates/mobile_core`
- `collab.ts`: `createCollabTicket(api, vaultId, filePath)` (`POST
  /sync/v1/vaults/{id}/collab/tickets` with `{ file_path }`, returns `{ ticket, expiresAt }`; tickets
  live one minute, so request one per connection attempt) and `collabSocketUrl(serverUrl, vaultId,
  path, ticket)` (ws/wss URL of `/sync/v1/vaults/{id}/collab` with `frames=binary`). Frame codecs
  and crypto live in `@pitaya/collab/wire`

## Boundaries

- Only `fetch`, Web APIs, and `@pitaya/platform`. No `node:`, Electron, argon2, SQLite, React, or DOM
  globals (enforced by `check-workspace-boundaries.ts`).
- Cryptography stays with the caller.

## Validation

```bash
bun run test -- --project sync-api
npx tsc -b packages/sync-api
bun run check:boundaries
```
