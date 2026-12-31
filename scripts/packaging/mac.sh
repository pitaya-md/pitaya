#!/usr/bin/env bash
# Builds what a release has for Macs with Apple Silicon: an image to install from, an archive for
# updates, and the symbols of the app.
#   scripts/packaging/mac.sh <output folder> [<signing identity> <notary profile>]
# The identity is a "Developer ID Application" certificate in the keychain, and the profile one that
# `xcrun notarytool store-credentials` put there. Without both, macOS asks people to allow the app.
set -euo pipefail

[ $# -eq 1 ] || [ $# -eq 3 ] || {
	sed -n '2,6s/^# //p' "$0" >&2
	exit 2
}
target=aarch64-apple-darwin
name=Pitaya-mac-arm64
identity=${2:--}
profile=${3:-}
root="$(cd "$(dirname "$0")/../.." && pwd)"
mkdir -p "$1"
output="$(cd "$1" && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

notarize() {
	xcrun notarytool submit "$1" --keychain-profile "$profile" --wait
}

cd "$root"
[ -z "$(git status --porcelain)" ] || {
	echo "commit your changes first, because the app names its commit" >&2
	exit 1
}
[ -n "${PITAYA_UPDATES_REPOSITORY:-}" ] && [ -n "${PITAYA_UPDATES_KEY:-}" ] ||
	echo "without PITAYA_UPDATES_REPOSITORY and PITAYA_UPDATES_KEY this app never looks for updates" >&2
export MACOSX_DEPLOYMENT_TARGET=12.0
cargo build --release --locked --target "$target" -p pitaya --bin pitaya
built="$(cargo metadata --format-version 1 --no-deps | sed 's/.*"target_directory":"\([^"]*\)".*/\1/')"
program="$built/$target/release/pitaya"
xcrun dsymutil --flat "$program" -o "$work/symbols"
gzip -c "$work/symbols" >"$output/$name.symbols.gz"
install -m 755 "$program" "$work/pitaya"
strip -x "$work/pitaya"
bun scripts/packaging/licenses.ts "$target" "$work/Licenses.txt"
mkdir "$work/image"
app=$work/image/Pitaya.app
scripts/bundle-mac.sh "$work/pitaya" "$work/image" "$(git rev-parse HEAD)" "$work/Licenses.txt" "$identity"

if [ -n "$profile" ]; then
	ditto -c -k --keepParent "$app" "$work/notarize.zip"
	notarize "$work/notarize.zip"
	xcrun stapler staple "$app"
fi
rm -f "$output/$name.zip" "$output/$name.dmg"
ditto -c -k --keepParent "$app" "$output/$name.zip"

ln -s /Applications "$work/image/Applications"
hdiutil create -volname Pitaya -srcfolder "$work/image" -format ULFO "$output/$name.dmg"
if [ -n "$profile" ]; then
	codesign --sign "$identity" --timestamp "$output/$name.dmg"
	notarize "$output/$name.dmg"
	xcrun stapler staple "$output/$name.dmg"
fi
shasum -a 256 "$output/$name.zip" "$output/$name.dmg" "$output/$name.symbols.gz"
