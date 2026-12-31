#!/usr/bin/env bash
# Makes an installer for Windows on x64 with an app to try, next to an installed Pitaya. It has no
# signature, so Windows warns people before the first start. Run it in Git Bash on Windows, with Visual
# Studio and NSIS installed.
#   scripts/bundle-windows.sh <binary> <output folder> <commit>
set -euo pipefail

[ $# -eq 3 ] || {
	sed -n '2,5s/^# //p' "$0" >&2
	exit 2
}
commit=$3
root="$(cd "$(dirname "$0")/.." && pwd)"
mkdir -p "$2"
output="$(cd "$2" && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
version="$(sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\(.*\)"/\1/p' "$root/Cargo.toml")"

cp "$1" "$work/pitaya.exe"
# Hermes needs the C runtime as libraries, and not every computer has them.
studio="$("$(cygpath --folder 42)/Microsoft Visual Studio/Installer/vswhere.exe" \
	-latest -products '*' -property installationPath | tr -d '\r')"
runtime="$(printf '%s\n' "$(cygpath --unix "$studio")"/VC/Redist/MSVC/*/x64/Microsoft.VC*.CRT |
	sort --version-sort | tail -n 1)"
for library in msvcp140 vcruntime140 vcruntime140_1; do
	cp "$runtime/$library.dll" "$work"
done

MSYS2_ARG_CONV_EXCL='*' makensis -INPUTCHARSET UTF8 -WX \
	"-DNAME=Pitaya Preview" -DID=app.pitaya.preview -DSCHEME=pitaya-preview \
	"-DVERSION=$version ($commit)" "-DNUMBERS=${version%%-*}" \
	"-DCONTENT=$(cygpath --windows "$work")" \
	"-DICON=$(cygpath --windows "$root/crates/pitaya/windows/pitaya.ico")" \
	"-DOUTPUT=$(cygpath --windows "$output/Pitaya-$commit.exe")" \
	"$(cygpath --windows "$root/scripts/packaging/windows/installer.nsi")"
