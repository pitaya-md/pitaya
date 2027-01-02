# Development Documentation

Guides for contributors working on the Pitaya codebase. Read [CONTRIBUTING.md](../../CONTRIBUTING.md)
first for the workflow, then the guide for the area you are changing.

| Guide | Covers |
| --- | --- |
| [Architecture](architecture.md) | Runtimes, packages, dependency boundaries, day-to-day rules |
| [Roadmap](roadmap.md) | The stages of the migration on desktop and mobile, and what finishes each |
| [Vault data model](data-model.md) | `VaultIndex`, note metadata and search indexes, state files, the `.pitaya` layout |
| [Code quality](code-quality.md) | Biome, TypeScript, the testing policy, React Doctor, CI |
| [Release](release.md) | Packages, signing, the manifest of updates and the licences of others |
| [Performance](performance.md) | Measuring the app and its parts, budgets |
| [Showcase](showcase.md) | A vault for studies, and the app that shows itself for a video |

Each package also has an `AGENTS.md` with its local rules, written for people and coding agents
alike. Read the root `AGENTS.md` and the one closest to the code you change.

## Default Gate

```bash
bun run check
bun run typecheck
bun run check:boundaries
bun run test
```

Mobile is validated through explicit scripts (`check:mobile`, `test:mobile`) when your change
touches it.
