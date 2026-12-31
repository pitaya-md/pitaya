# AGENTS.md

`@pitaya/sync-api` is the fetch-only client for the parts of the Pitaya server that are not in Rust yet:
files, members, links, templates and live editing. Sign-in, account keys and vaults belong to
`crates/mobile_core`; the caller brings the access token through a `TokenProvider`.

## Ownership

- `client.ts`: `ApiClient` (optional `X-Device-ID`, one 401 refresh-and-retry through a
  `TokenProvider`), `normalizeServerUrl`, `withQuery`, `segment`
- `errors.ts`: `SyncError` with `kind`, `status`, generic `code`/`detail` parsed from the JSON body,
  and `blockCode` for subscription denials; `expectOk`, `subscriptionAccessMessage`
- `mappers.ts`: defensive snake_case → camelCase mappers over `unknown` payloads (accept bare arrays
  or `{ devices | vaults | members | invites: [] }` wrappers; typed subscription `status`). The vault
  overview maps `my_access` (falling back to the role's base access when absent), `groups`,
  `access_rules`, and member `public_key`. An access level, or a role without `my_access`, that this
  version does not know throws a `SyncError` with code `unknown_access`: reading it as "none" would
  make the sync engine remove local files
- `endpoints.ts`: sign-in requests that only `apps/web` uses, capabilities, account overview, vault overview and settings, members, groups
  (`listGroups`/`createGroup`/`updateGroup`/`deleteGroup`), path access rules
  (`listAccessRules`/`setAccessRule`; `null` when a rule was deleted), sealed vault keys, devices,
  and subscription status
- `files.ts`: sync file, history, and change-feed endpoints used by the sync engine.
  `listFileIndex` returns files plus `X-Latest-Event-ID` (seed the event cursor from it, never from
  `/changes`); `downloadBatch` streams `application/vnd.pitaya.batch` frames
  (`[u32 header len][JSON header][u64 body len][body]`) to a callback without buffering the whole
  response; uploads send `X-File-Path` URI-encoded with `X-File-Path-Encoding: uri`;
  `updateVaultCursor` reports the per-vault cursor. Versions are the server's file version (the one
  `X-Base-Version` is compared with): `downloadFile` returns `{ bytes, version }` and a numeric
  `version` resolves to the content in effect at that version; `uploadFile` and `deleteFile` accept
  a base version and fail with `isVersionConflict` on `409 conflict`; `fileInfo` reads the current
  remote state
- `collab.ts`: `createCollabTicket(api, vaultId, filePath)` (`POST
  /sync/v1/vaults/{id}/collab/tickets` with `{ file_path }`, returns `{ ticket, expiresAt }`; tickets
  live one minute, so request one per connection attempt) and `collabSocketUrl(serverUrl, vaultId,
  path, ticket)` (ws/wss URL of `/sync/v1/vaults/{id}/collab` with `frames=binary`). Frame codecs
  and crypto live in `@pitaya/collab/wire`
- `shares.ts`: public note link endpoints (list/create/publish ciphertext/expiry/revoke) and the
  public `fetchSharedContent`; it never sees link keys or plaintext

## Boundaries

- Only `fetch`, Web APIs, and `@pitaya/platform`. No `node:`, Electron, argon2, SQLite, React, or DOM
  globals (enforced by `check-workspace-boundaries.ts`).
- Cryptography stays in the Rust core and in `@pitaya/sync-engine`.

## Validation

```bash
bun run test -- --project sync-api
npx tsc -b packages/sync-api
bun run check:boundaries
```

## Templates

- `templates.ts` wraps `/sync/v1/vaults/{id}/templates` and the public `/template/v1/*` routes. JSON is
  snake_case, lists are bare arrays and payloads travel as base64. Encryption is decided by the
  caller (team payloads are sealed with the vault key before they reach this client).
