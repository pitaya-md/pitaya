#!/usr/bin/env bash
# Builds the installer of a release for Windows on x64, which is also what installed apps update with,
# and the symbols of the app.
# Run it in Git Bash on Windows, from a "x64 Native Tools Command Prompt" of Visual Studio.
#   scripts/packaging/windows.sh <output folder> [<certificate>]
# The certificate is the SHA-1 thumbprint of one for code signing in the store of the user. Without
# it, Windows warns people before the first start.
set -euo pipefail

[ $# -eq 1 ] || [ $# -eq 2 ] || {
	sed -n '2,7s/^# //p' "$0" >&2
	exit 2
}
target=x86_64-pc-windows-msvc
certificate=${2:-}
root="$(cd "$(dirname "$0")/../.." && pwd)"
mkdir -p "$1"
output="$(cd "$1" && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

cd "$root"
[ -z "$(git status --porcelain)" ] || {
	echo "commit your changes first, so that the app is that of a commit" >&2
	exit 1
}
[ -n "${PITAYA_UPDATES_REPOSITORY:-}" ] && [ -n "${PITAYA_UPDATES_KEY:-}" ] ||
	echo "without PITAYA_UPDATES_REPOSITORY and PITAYA_UPDATES_KEY this app never looks for updates" >&2
version="$(sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\(.*\)"/\1/p' Cargo.toml)"

cargo build --release --locked --target "$target" -p pitaya --bin pitaya
built="$(cargo metadata --format-version 1 --no-deps | sed 's/.*"target_directory":"\([^"]*\)".*/\1/')"
built="$(cygpath --unix "${built//\\\\/\\}")/$target/release"
cp "$built/pitaya.exe" "$work/pitaya.exe"
gzip -c "$built/pitaya.pdb" >"$output/Pitaya-windows-x64.symbols.gz"
bun scripts/packaging/licenses.ts "$target" "$(cygpath --windows "$work/Licenses.txt")"
# Hermes needs the C runtime as libraries, and not every computer has them.
for library in msvcp140 vcruntime140 vcruntime140_1; do
	cp "$(cygpath --unix "${VCToolsRedistDir:?}")"/x64/Microsoft.VC*.CRT/$library.dll "$work"
done

options=(-INPUTCHARSET UTF8 -WX "-DVERSION=$version" "-DNUMBERS=${version%%-*}")
if [ -n "$certificate" ]; then
	sign="signtool sign /sha1 $certificate /fd sha256 /tr http://timestamp.digicert.com /td sha256"
	MSYS2_ARG_CONV_EXCL='*' $sign "$(cygpath --windows "$work/pitaya.exe")"
	options+=("-DSIGN=$sign")
fi
options+=("-DCONTENT=$(cygpath --windows "$work")")
options+=("-DICON=$(cygpath --windows "$root/crates/pitaya/windows/pitaya.ico")")
options+=("-DOUTPUT=$(cygpath --windows "$output/Pitaya-windows-x64.exe")")
MSYS2_ARG_CONV_EXCL='*' makensis "${options[@]}" \
	"$(cygpath --windows "$root/scripts/packaging/windows/installer.nsi")"
sha256sum "$output/Pitaya-windows-x64.exe" "$output/Pitaya-windows-x64.symbols.gz"
