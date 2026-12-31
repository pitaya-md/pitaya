# Contributing To Pitaya

Thanks for helping improve Pitaya. Bug reports, docs fixes, design feedback, plugins, themes and
pull requests are all welcome. By taking part you agree to follow the
[Code of Conduct](CODE_OF_CONDUCT.md).

## Before You Start

- Search the [issues](https://github.com/pitaya-md/pitaya/issues) and the
  [forum](https://github.com/pitaya-md/pitaya/discussions) first. Issues are for bugs and for work that
  is accepted. Questions and ideas start in the forum.
- Small fixes (typos, focused bugs, docs) can go straight to a pull request.
- For features, public APIs (`@pitaya.md/api`), sync, editor behavior, file formats under
  `.pitaya/`, or package boundary changes, open a
  [feature request](https://github.com/pitaya-md/pitaya/discussions/categories/feature-requests) first
  with the problem, the proposed approach, and the tradeoffs. Start the work when it has an issue. This
  avoids work that cannot be merged.
- Keep pull requests focused. One problem per PR; no drive-by refactors or mass formatting.
- Security issues go through [SECURITY.md](SECURITY.md), never a public issue.

## Local Setup

Requirements:

- [Bun](https://bun.sh/) **1.3.3** (the repository `packageManager`).
- [Node.js](https://nodejs.org/) **22** for the performance harness and release scripts.
- Git with LF line endings (enforced by `.gitattributes`).
- Go, only if you work on the [sync server](https://github.com/pitaya-md/sync).

```bash
git clone https://github.com/pitaya-md/pitaya.git
cd pitaya
bun install
cargo test --workspace
```

The desktop app needs the Rust toolchain pinned in `rust-toolchain.toml` and, on macOS, the Xcode
Command Line Tools. Shaders compile at runtime, so the full Xcode is needed only for iOS.

Mobile (`apps/mobile`, Expo) and web (`apps/web`, TanStack Start) have their own scripts:
`bun run dev:mobile`, `bun run dev:web`. See [`apps/web/README.md`](apps/web/README.md) and
[`apps/mobile/README.md`](apps/mobile/README.md).

## Repository Map

See the map in the [README](README.md#repository-map). Each app and package has an `AGENTS.md`
describing what it owns, its rules, and its validation. Read the nearest one before changing code
in that area.

## Validation

Run the gate for every area you touched before opening a pull request. The workflows `CI` and
`Mobile and Web` run the same commands when a maintainer starts them.

| Area | Commands |
| --- | --- |
| Desktop and shared packages | `bun run check`, `bun run typecheck`, `bun run check:boundaries`, `bun run test` |
| React-facing desktop changes | `bun run doctor` |
| Mobile | `bun run check:mobile`, `bun run typecheck:mobile`, `bun run test:mobile` |
| Web | `bun run check:web`, `bun run typecheck:web`, `bun run test:web` |
| Performance-sensitive changes | `cargo run --release -p app_benchmarks -- small` |

`bun run check:fix` applies Biome formatting and safe fixes.

### Testing Policy

Add or update tests for **critical logic only**: sync, plugin and theme loading, file formats and
data integrity (indexes, migrations, vault files), and security-relevant code. We do not add
per-component UI tests. A test should protect behavior that would silently lose or corrupt data, or
break a public contract, if it regressed.

### Performance

Pitaya targets large vaults (50k notes). Measure before and after a performance change as
[Performance](docs/development/performance.md) says, and include the numbers in the PR. Changes without a measured gain are not merged as optimizations.

## Commits And Pull Requests

- Commit subjects and pull request titles follow
  [Conventional Commits](https://www.conventionalcommits.org/): `feat(sync): ...`,
  `fix(editor): ...`, `docs: ...`, `chore(deps): ...`. Use English.
- Branches use the same types: `<type>/<short-description>`, such as `fix/quick-finder-create-row`.
  Never name one after a thread, a session, or an agent.
- Labels come from the title and from the changed paths (`.github/labeler.yml`), so nobody has to set
  them. Add a new crate or package there when it belongs to one area.
- Fill in every section of the pull request template: summary, testing, self-review, release notes.
  UI changes need pictures in the Paper and Ink themes.
- Update docs in the same PR when you change behavior, commands, settings, or a public contract:
  the package `AGENTS.md`, [`docs/`](docs/README.md), and the pages of
  [pitaya-md/docs](https://github.com/pitaya-md/docs) for user-facing changes.
- Maintainers squash-merge. Expect review comments about scope, package ownership, or tests; that is
  normal.

## Working With Coding Agents

Many contributors use coding agents (Claude Code, Codex, Cursor, Copilot, Gemini and others). They
are welcome, with a few rules:

- [`AGENTS.md`](AGENTS.md) at the root and in each app/package is the single source of project
  guidance. `CLAUDE.md` files only import it; do not add tool-specific copies of the rules.
- You are the author. Review every line an agent wrote, run the validation above yourself, and be
  ready to explain the change in review. Unreviewed, unvalidated agent output will be closed.
- Do not commit agent state, plans, transcripts or caches (`.claude/`, `.codex/`, `.cursor/`,
  `.agents/`, `plans/`, local memory files). `.gitignore` covers the common ones; check
  `git status` before committing.
- Keep `AGENTS.md` files short and factual: rules, ownership, and validation. Do not paste session
  notes or long histories into them.

## Plugins And Themes

Community plugins and themes live in their own repositories and are listed through the
[Marketplace](https://github.com/pitaya-md/marketplace). Start with the
[plugin docs](https://github.com/pitaya-md/docs/blob/main/plugins/overview.mdx) and
[theme docs](https://github.com/pitaya-md/docs/blob/main/themes/overview.mdx), and the
[CLI](https://github.com/pitaya-md/cli) (`pitaya create`, `pitaya dev`, `pitaya check`).

## License

Pitaya is licensed under the [GNU Affero General Public License v3.0 or later](LICENSE). By
submitting a contribution you agree that it is licensed under the same terms (inbound = outbound);
there is no CLA. The plugin API package, [`packages/plugin-api`](packages/plugin-api)
(`@pitaya.md/api`), is [MIT licensed](packages/plugin-api/LICENSE) so plugins can use any license.
