# AGENTS.md

`@pitaya/sync-api` is the fetch-only client for the parts of the Pitaya server that are not in Rust yet:
live editing and what the server offers. Sign-in, account keys, vaults, members, public notes, shared
templates and sync belong to `crates/mobile_core`; the caller brings the access token through a `TokenProvider`.

## Ownership

- `client.ts`: `ApiClient` (optional `X-Device-ID`, one 401 refresh-and-retry through a
  `TokenProvider`), `normalizeServerUrl`, `withQuery`, `segment`
- `errors.ts`: `SyncError` with the HTTP `status`; `expectOk`
- `mappers.ts`: defensive snake_case → camelCase mappers over `unknown` payloads
- `endpoints.ts`: the capabilities of a server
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
