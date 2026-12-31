#!/usr/bin/env bash
# Makes a package for Fedora on x64 with an app to try, next to an installed Pitaya.
#   scripts/bundle-fedora.sh <binary> <output folder> <commit>
set -euo pipefail

[ $# -eq 3 ] || {
	sed -n '2,3s/^# //p' "$0" >&2
	exit 2
}
binary="$(realpath "$1")"
commit=$3
id=app.pitaya.preview
root="$(cd "$(dirname "$0")/.." && pwd)"
files="$root/scripts/packaging/linux"
mkdir -p "$2"
output="$(cd "$2" && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
version="$(sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\(.*\)"/\1/p' "$root/Cargo.toml")"

usr="$work/files/usr"
install -D -m 755 "$binary" "$usr/bin/pitaya-preview"
strip --strip-unneeded "$usr/bin/pitaya-preview"
for size in 16 32 48 64 128 256 512; do
	install -D -m 644 "$files/icons/$size.png" "$usr/share/icons/hicolor/${size}x$size/apps/$id.png"
done
mkdir -p "$usr/share/applications"
sed -e 's/^Name=.*/Name=Pitaya Preview/' \
	-e 's/^Exec=pitaya /Exec=pitaya-preview /' \
	-e 's/app\.pitaya\.desktop/app.pitaya.preview/' \
	-e 's/x-scheme-handler\/pitaya;/x-scheme-handler\/pitaya-preview;/' \
	"$files/app.pitaya.desktop.desktop" >"$usr/share/applications/$id.desktop"

# The time comes first in the release, so that the package of a later build replaces this one.
cat >"$work/pitaya.spec" <<SPEC
%global debug_package %{nil}
%global __os_install_post %{nil}
%global _build_id_links none
Name: pitaya-preview
Version: ${version/-/\~}
Release: 0.$(date -u +%Y%m%d%H%M%S).g${commit:0:8}
Summary: Local-first Markdown workspace, to try before a change is merged
License: AGPL-3.0-or-later
Requires: (vulkan-loader or libglvnd-egl)
Recommends: mesa-vulkan-drivers
Recommends: xdg-desktop-portal
Recommends: xdg-utils

%description
Pitaya of commit $commit. It has its own data folder and starts with a vault for tests.

%install
cp -a "$work/files/." "%{buildroot}/"

%files
/usr/bin/pitaya-preview
/usr/share/applications/$id.desktop
/usr/share/icons/hicolor/*/apps/$id.png
SPEC
rpmbuild -bb --quiet --target x86_64 \
	--define "_topdir $work/rpm" \
	--define "_binary_payload w3.zstdio" \
	"$work/pitaya.spec"
install -m 644 "$work"/rpm/RPMS/x86_64/*.rpm "$output/Pitaya-$commit.rpm"
rpm -qp --requires "$output/Pitaya-$commit.rpm"
