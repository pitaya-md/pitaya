# Performance

Performance changes are measured, not guessed. Profile first, change one thing, and keep the change
only if the numbers move. Nothing here runs in CI. Run it by hand when a number matters.

## The whole app

`app_benchmarks` starts the real app on generated vaults, with sync off and on, and prints a report
in Markdown. It follows the `*_benchmarks` crates of Zed: a program that runs the real code without a
visible window, and no framework.

```bash
cargo run --release -p app_benchmarks                      # all vaults
cargo run --release -p app_benchmarks -- small             # one vault, a quick check
cargo run --release -p app_benchmarks -- --runs 5 large    # more starts, less noise
cargo run --release -p app_benchmarks > report.md          # progress stays on the screen
```

On Linux, add `--features pitaya/linux-windows`, which needs the libraries that
[Release](release.md#linux) names. Without it GPUI has no text system there: every letter has no shape
and no cost, so memory and typing look better than in the app that people install. Such a report
compares two versions, but only with another one that was built the same way.

| Vault | Holds |
| --- | --- |
| `small` | 200 short notes |
| `large` | 50,000 short notes, the size that Pitaya is made for |
| `long` | 40 notes of about 500 KB each |

The vaults are written to a temporary folder and are the same on every computer. Your own vaults,
settings and keychain are never touched. The sync server is `sync_test_server`, in another process
than the app, so its memory does not count.

The report starts with the version of the app and the computer: system, processor, cores and memory. It
names no computer, person or folder, because it is published with a release.

### The app that people install

`--app` measures the program of a package instead of the app that was built into `app_benchmarks`:

```bash
cargo run --release -p app_benchmarks -- --app <program> --commit "$(git rev-parse HEAD)" > report.md
```

The package has to come from the same commit as `app_benchmarks`. The app has a way to start for this,
which `pitaya --help` leaves out: `pitaya --measure-app <folder> [<port>]`. It opens no window and
prints what it measured as JSON. The folder needs the file `pitaya-measurement.json`, which only
`app_benchmarks` writes, next to a generated vault, so no vault of a person can be measured. The app
then uses no keychain, does not look for updates, and syncs only with a server at that port of the same
computer. The code is in `crates/pitaya/src/measure.rs`.

### Other uses of the vaults

To try something else on one of these vaults, write it to a new folder:

```bash
cargo run --release -p app_benchmarks -- generate large ~/Large
```

### What the numbers mean

| Number | Measures |
| --- | --- |
| First start until ready | the start that reads every note, before there is a cache |
| Idle, mean | resident memory over 5 seconds, 3 seconds after the app is ready |
| After use, mean | the same after opening 20 notes, scrolling, searching and typing, with the last note open |
| Peak | the most resident memory that a look every 50 ms saw |
| Open the vault | from the start of the app to its first frame with the vault |
| Ready | from the start of the app until both indexes and sync are up to date |
| Open a note | from the request to the complete frame, with one tab at a time |
| Search | from the query to the frame with its results |
| Scroll | each complete frame while the last note scrolls down and back up |
| Keystroke | from the key in the middle of a note to the complete frame |

- Frames are laid out and painted into a scene. What the GPU does with them is left out, and on Linux
  so is the memory of the GPU, because the app runs there without a window system.
- Compare only numbers from the same computer. Those of a cloud machine say nothing about a Mac.
- Close other programs, and measure before and after a change with the same command. A difference
  smaller than the one between two equal runs is noise.

## One part of the app

A `cargo bench` names what it measures in the comment at its top.

| Command | Measures |
| --- | --- |
| `cargo bench -p vault` | opening and changing a vault of 50,000 notes |
| `cargo bench -p search` | the full text index |
| `cargo bench -p notes_index` | the index of links, tags and tasks |
| `cargo bench -p graph -- [notes] [links]` | the notes graph: reading it, filters, and one step of the forces |
| `cargo bench -p markdown` | parsing notes of 1 MB |
| `cargo bench -p editor`, `cargo bench -p markdown_ui` | keystrokes, find and replace |
| `cargo bench -p properties` | a database view of 20,000 rows |
| `cargo bench -p memory` | recall of the agent memory |

`bun run bench` and `bun run bench:large-vault` measure the TypeScript packages of mobile and web, see
[tools/benchmarks](../../tools/benchmarks/README.md).

## Budgets

The goals on the computer of a person, for a vault of 50,000 notes (p95):

| Metric | Budget |
| --- | --- |
| Launch to typing | 1.5 s |
| Open a 5k-line note | 80 ms |
| Typing latency | 16 ms |
| Quick Finder or Command Palette, first open / next opens | 120 / 50 ms |
| Quick Finder, per key | 30 ms |
| Vault search | 100 ms |
| Database with 10k rows: open / filter | 300 / 100 ms |
| Idle memory, all processes | 800 MB |

## Rules That Came From Measuring

- **Lazy loading:** keep heavy modules lazy. CodeMirror values load through the `@pitaya/editor`
  runtime loader, and overlays are preloaded at idle.
- **Incremental updates:** prefer patching over rebuilding. `VaultIndex` deltas replaced full tree
  rebuilds. One change at 50k files went from about 30 ms to 0.25 ms.
- **Renderer thread:** keep parsing off it when it can move. Search snippets are built in the
  search worker.
- **Startup work:** do not run two heavy jobs at once on the renderer during startup. Running
  search and metadata indexing in parallel made the first Quick Finder open about five times
  slower.
- **Concurrency:** measure any limit before adding it. A 32-way `stat` limit in `scanVault` made
  opening a vault 1.8 s slower at 50k files, because the waiting queue was the bottleneck.
- **React Compiler:** measured and dropped. It brought no gain and added memory and build time.
