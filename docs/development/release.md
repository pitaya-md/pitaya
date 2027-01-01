# Release

`scripts/packaging` makes what a release on GitHub holds. No workflow runs it, and nothing here
publishes anything.

| Script | Makes |
| --- | --- |
| `keys.ts` | the key pair that signs updates, once for the life of the app |
| `licenses.ts` | the licences of everything in the app, as one file |
| `mac.sh` | `Pitaya-mac-arm64.dmg` to install from, and the `.zip` that installed apps update from |
| `linux.sh` | `Pitaya-linux-x64.AppImage`, which updates itself, and `Pitaya-linux-x64.deb` and `Pitaya-linux-x64.rpm`, which do not |
| `windows.sh` | `Pitaya-windows-x64.exe`, the installer, which installed apps also update with |
| `frames.ts` | an error log with the names of the functions, from the symbols of its version |
| `manifest.ts` | `pitaya-update.json` and its signature |

## The update key

`bun scripts/packaging/keys.ts <folder>` writes the private key into a file that only you can read,
and prints the public one. An installed app accepts nothing that another key signed, so a lost key
means that everyone has to install by hand once. Never put the private key into the repository, a
script or a variable.

## A version

1. Set the version in `[workspace.package]` of `Cargo.toml`. Only a version above the installed one is
   offered. One with a hyphen, such as `1.0.0-beta.1`, is for the beta channel.
2. Say where updates come from. These values become part of the app, and none of them is secret:

   ```bash
   export PITAYA_UPDATES_REPOSITORY=<owner/name>
   export PITAYA_UPDATES_KEY=<public key>
   ```

   Say where the page with the plans is too, once it is online. Nothing warns about a build without it,
   which has no "Meet the Dragon".

   ```bash
   export PITAYA_PLANS_PAGE=https://pitaya.software/pricing
   ```

   The official sync server is `https://api.pitaya.software`. Only a build for another one sets
   `PITAYA_SYNC_SERVER`.

3. Make the packages of each platform.
4. Measure the app in the packages, see [Benchmarks](#benchmarks).
5. Put all packages into one folder and sign their manifest:

   ```bash
   bun scripts/packaging/manifest.ts <folder> "$PITAYA_UPDATES_REPOSITORY" <private key file> <notes file>
   ```

6. Create the release with the tag `v<version>` and upload the whole folder. Upload the manifest last,
   because apps look for updates as soon as it is there. A beta version is a prerelease.

## Symbols

The released app has no names of functions, which makes it about 36 MB smaller on Linux. Each script
keeps them in `Pitaya-<platform>.symbols.gz`, with the files and lines. They fit only the app of the
same build, so upload them with the release: nobody can make them again. Apps do not download them.

The app and its symbols name the folders of the build, with the user name of a personal one. Build a
release from a folder such as `/opt/pitaya`, with `CARGO_HOME` in such a folder too.

A panic in the error log of a released app then has only addresses in the program. Take the version and
the platform from the last line before it that says "started on", and the symbols of that release:

```bash
gunzip Pitaya-linux-x64.symbols.gz
bun scripts/packaging/frames.ts Pitaya-linux-x64.symbols Pitaya.log
```

It needs `llvm-symbolizer` of LLVM. Only the way for Linux was tried. For Windows, name the file
`pitaya.pdb`, put it next to the `pitaya.exe` of that version, and give the script the `.exe`.

## Benchmarks

The report of a version comes from the program that people install, so take it out of the finished
package. On the computer that made the package, with the same commit checked out:

```bash
cargo run --release -p app_benchmarks -- --app <program> --commit "$(git rev-parse HEAD)" \
	> <folder>/Pitaya-<platform>-benchmarks.md
```

| Platform | Program |
| --- | --- |
| macOS | `Pitaya.app/Contents/MacOS/pitaya`, after `ditto -x -k Pitaya-mac-arm64.zip <folder>` |
| Linux | `usr/bin/pitaya`, after `dpkg-deb -x Pitaya-linux-x64.deb <folder>` |
| Windows | `%LOCALAPPDATA%\Programs\Pitaya\pitaya.exe`, after the installer ran |

It builds `app_benchmarks` first, then measures for about 10 minutes, and needs no screen. Run nothing
else meanwhile, and compare a version only with one that was measured on the same computer.
[Performance](performance.md) says what the numbers mean, and what the measured app leaves alone. No
workflow runs this step yet.

## macOS

```bash
scripts/packaging/mac.sh <folder> "Developer ID Application: <name> (<team>)" <notary profile>
```

It needs a Mac with Xcode 26 or later, for the icon of macOS 26, and `bun install --frozen-lockfile`. The
certificate is in the keychain. The profile is too, and holds the Apple account:

```bash
xcrun notarytool store-credentials <notary profile>
```

Without a certificate and a profile the app is signed for no one, and macOS asks each person to allow
it in the settings of the system.

Every app, also one to try a branch, has `scripts/packaging/mac/Pitaya.icns`: the picture of the icon
at 824 of 1024 pixels, as the template of Apple asks. Before macOS 26 it is the icon. It also has the
one that `actool` makes from `icon.icon`, which macOS 26 prefers and which has a dark version. When
`actool` fails, a release stops, and an app to try a branch goes on with a warning and without it.

`apps/mobile/assets/icon.icon/icon.json` was written without Icon Composer and **never compiled**. When
`actool` stops at it, `git checkout aa8364bc -- apps/mobile/assets/icon.icon` brings back the last icon
that Icon Composer saved.

The app has the identifier `app.pitaya.desktop` and opens `pitaya://` links. The app of
`scripts/bundle-mac.sh` without licences is only for trying a branch: it is `app.pitaya.preview`, opens
`pitaya-preview://`, and runs next to an installed Pitaya.

The signed app has the hardened runtime and no entitlements, because it needs none. Hermes only
interprets: the library for macOS is built without its compiler to machine code, and `plugin_host`
does not turn that on. The app loads no library while it runs but those of the system. A change to
either needs an entitlement, or the signed app stops where an unsigned one goes on.

There is no package for Macs with Intel. `libhermes-sys` has no built Hermes for them, and its sources
are not in the package.

## Linux

```bash
apt-get install dpkg-dev binutils squashfs-tools rpm \
	libfontconfig-dev libfreetype-dev libxcb1-dev libxkbcommon-dev libxkbcommon-x11-dev
bun install --frozen-lockfile
scripts/packaging/linux.sh <folder>
```

Build it on the oldest Debian or Ubuntu that the app has to run on, because it does not start with an
older glibc than the one it was built with. The script ends with the glibc that the app needs.

Windows on X11 and Wayland come with the feature `linux-windows` of `pitaya`. It is off by default,
since linking then needs the libraries above. Without it the app builds and passes its tests, but
opens no window. To use the app on Linux:

```bash
cargo run -p pitaya --features linux-windows
```

The workflow `Linux build` makes a package for Fedora on x64 with an app to try a branch. Run it by
hand with the branch as input, and its page has the `.rpm` to download. `scripts/bundle-fedora.sh`
makes the package from a built `preview` binary. The app is `app.pitaya.preview`, starts with
`pitaya-preview`, keeps its state and a test vault in `~/.local/share/pitaya-preview`, and opens
`pitaya-preview://`. The package has no signature. It is built on Ubuntu 24.04, whose glibc 2.39 is
older than that of every Fedora with support.

The program in it has no names of functions, which makes it about 70 MB smaller. To read a panic of it,
build the `preview` binary of the same commit again, on the same system and in the same folder as the
workflow, and give that binary to `scripts/packaging/frames.ts` as the symbols.

The `.deb` and the `.rpm`, which is for Fedora, add the app to the menu of the desktop and open
`pitaya://` links with it. The `.rpm` has no signature. An AppImage is only a file, so its links open
after the person adds it to the desktop, for instance with Gear Lever.

An AppImage is a small program with the app behind it. The script downloads that program from
[type2-runtime](https://github.com/AppImage/type2-runtime) in the version whose digest it names.
Change both together, and `linux/appimage-licenses.txt` with them. The program with
this digest passed the check of the signature that the project publishes next to it. Do the same for
a new version, with `signing-pubkey.asc` from the repository of the project:

```bash
gpg --import signing-pubkey.asc
gpg --verify runtime-x86_64.sig runtime-x86_64
```

The key had the fingerprint `570C 77AC EA40 C0F1 B758 902C BF96 CCA5 6490 F695` on 2026-12-26. It
comes from the same project as the program, so this shows who signed it, and does not help if somebody
took over the whole project.

## Windows

```bash
bun install --frozen-lockfile
scripts/packaging/windows.sh <folder> <thumbprint of the certificate>
```

It needs Windows on x64 with Visual Studio 2026 and its tools for C++, Rust, Bun, Git Bash and
[NSIS](https://nsis.sourceforge.io) 3.09 or later. The built Hermes of `libhermes-sys` 0.5.4 comes from
version 14.52 of those tools, and an older one, such as 14.44 of Visual Studio 2022, cannot link it. Start
Git Bash from the "x64 Native Tools Command Prompt", so that `signtool` and the libraries of the C runtime
are found. The certificate is one for code signing in the store of the user. Without it SmartScreen warns
people about the installer.

The installer asks nothing and needs no administrator: it puts the app into
`%LOCALAPPDATA%\Programs\Pitaya`, adds it to the start menu and lets it open `pitaya://` links. To
remove the app leaves its data in `%LOCALAPPDATA%\Pitaya` and all vaults. The data is not in the
folder that can follow a person to another computer, because it holds paths, window places and the
lock of this one.

There is no package for ARM, because `libhermes-sys` has no built Hermes for it.

The workflow `Windows build` makes an installer with an app to try a branch. Run it by hand with the
branch as input, and its page has the `.exe` to download. `scripts/bundle-windows.sh` makes the
installer from a built `preview` binary. The app is `app.pitaya.preview`, is "Pitaya Preview" in the start
menu, keeps its state and a test vault in `%LOCALAPPDATA%\Pitaya Preview`, and opens
`pitaya-preview://`. The installer has no signature.

**`windows.sh` never ran on Windows.** `windows/installer.nsi` was tried in Wine with another program in
place of the app: it installed, updated, gave up when the app stayed open, and removed everything. Wine
does not keep the identity of the shortcut, `app.pitaya.desktop`, so look at that on Windows: the
taskbar shows one icon for the app and its pinned shortcut.

## Licences

`licenses.ts` collects the licence files of every Rust and JavaScript package in the app, and fails for
a package whose terms it cannot find. What comes without a package, such as fonts and the parts of
Hermes, is listed by hand in [THIRD_PARTY.md](../THIRD_PARTY.md): add to it when you bring in the work
of others. A packaged app shows the file with Help > Licenses.
