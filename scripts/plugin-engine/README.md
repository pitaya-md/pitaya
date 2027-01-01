# The plugin engine for phones

Plugins run in [Hermes](https://github.com/rust-hermes/hermes), through the crate `rusty_hermes`. That
crate downloads a finished Hermes for computers, but has none for Android and iPhone. We build it from
the same sources and keep it in a release of this repository.

- `build.sh` builds it. Android works on Linux and on a Mac, the iPhone only on a Mac with Xcode.
- `archives.sha256` names the archives that we accept.
- `fetch.sh` downloads the one for a target, compares it with that list, and prints the Cargo
  configuration that links it.

The version is that of `libhermes-sys` in `Cargo.lock`. The binding in the archive and the Rust code
must be the same version, so a new `rusty_hermes` needs new archives:

1. Set `version` in both scripts, and `commit` in `build.sh` to the commit of the tag
   `libhermes-sys/v<version>`.
2. Run `build.sh android` and `build.sh ios`, and put the sums that they print in `archives.sha256`.
3. Publish the archives as a **prerelease** with the tag `plugin-engine-<version>`. The app looks for
   its updates in the latest release, and a prerelease never is the latest.

Each archive has the licenses of what is in it.
