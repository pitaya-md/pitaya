#!/usr/bin/env bash
# Builds what a release has for Linux on x64: an AppImage, which updates itself, a .deb, a .rpm
# for Fedora, and the symbols of all.
#   scripts/packaging/linux.sh <output folder>
set -euo pipefail

[ $# -eq 1 ] || {
	sed -n '2,4s/^# //p' "$0" >&2
	exit 2
}
target=x86_64-unknown-linux-gnu
name=Pitaya-linux-x64
id=app.pitaya.desktop
runtime=https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-x86_64
runtime_sha256=2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d
# What a desktop may not have, and the AppImage therefore brings along.
bundled=(libxkbcommon.so.0 libxkbcommon-x11.so.0 libxcb-xkb.so.1)
root="$(cd "$(dirname "$0")/../.." && pwd)"
files="$root/scripts/packaging/linux"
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
curl --fail --silent --show-error --location --output "$work/runtime" "$runtime"
echo "$runtime_sha256  $work/runtime" | sha256sum --check --quiet

# The libraries of the AppImage need the older kind of path to find each other.
cargo rustc --release --locked --target "$target" -p pitaya --bin pitaya --features linux-windows \
	-- -C 'link-arg=-Wl,--disable-new-dtags,-rpath,$ORIGIN/../lib/pitaya'
built="$(cargo metadata --format-version 1 --no-deps | sed 's/.*"target_directory":"\([^"]*\)".*/\1/')"
program="$built/$target/release/pitaya"
objcopy --only-keep-debug "$program" "$work/symbols"
gzip -c "$work/symbols" >"$output/$name.symbols.gz"
rm "$work/symbols"

package="$work/deb"
install -D -m 755 "$program" "$package/usr/bin/pitaya"
strip --strip-unneeded "$package/usr/bin/pitaya"
install -D -m 644 "$files/$id.desktop" "$package/usr/share/applications/$id.desktop"
for size in 16 32 48 64 128 256 512; do
	install -D -m 644 "$files/icons/$size.png" \
		"$package/usr/share/icons/hicolor/${size}x$size/apps/$id.png"
done
documents="$package/usr/share/doc/pitaya"
mkdir -p "$documents"
bun scripts/packaging/licenses.ts "$target" "$documents/Licenses.txt"
chmod 644 "$documents/Licenses.txt"

image="$work/image"
cp -r "$package" "$image"
mkdir -p "$image/usr/lib/pitaya"
{
	printf '\n## Libraries of the AppImage\n\n'
	cat "$files/appimage-licenses.txt"
	for library in "${bundled[@]}"; do
		found="$(ldd "$package/usr/bin/pitaya" | sed -n "s/^[[:space:]]*$library => \([^ ]*\) .*/\1/p")"
		found="$(realpath "$found")"
		install -m 644 "$found" "$image/usr/lib/pitaya/$library"
		owner="$(dpkg-query --search "$found" | cut -d: -f1)"
		printf '\n%s\n\n' "$library"
		cat "/usr/share/doc/$owner/copyright"
	done
} >>"$image/usr/share/doc/pitaya/Licenses.txt"
ln -s usr/bin/pitaya "$image/AppRun"
ln -s "usr/share/applications/$id.desktop" "$image/$id.desktop"
ln -s "usr/share/icons/hicolor/512x512/apps/$id.png" "$image/$id.png"
ln -s "$id.png" "$image/.DirIcon"
mksquashfs "$image" "$work/content" -root-owned -noappend -no-progress -quiet -comp zstd
cat "$work/runtime" "$work/content" >"$work/app"
install -m 755 "$work/app" "$output/$name.AppImage"

mkdir "$work/debian" "$package/DEBIAN"
printf 'Source: pitaya\n\nPackage: pitaya\nArchitecture: amd64\n' >"$work/debian/control"
needed="$(cd "$work" && dpkg-shlibdeps -O "$package/usr/bin/pitaya" | sed -n 's/^shlibs:Depends=//p')"
cat >"$package/DEBIAN/control" <<CONTROL
Package: pitaya
Version: ${version/-/\~}
Architecture: amd64
Maintainer: Pitaya contributors
Installed-Size: $(du -sk "$package/usr" | cut -f1)
Depends: $needed, libvulkan1 | libegl1
Recommends: mesa-vulkan-drivers, xdg-desktop-portal, xdg-utils
Section: editors
Priority: optional
Description: Local-first Markdown workspace
 Notes are plain Markdown files in a folder of your own.
CONTROL
dpkg-deb --root-owner-group --build "$package" "$output/$name.deb"

cat >"$work/pitaya.spec" <<SPEC
%global debug_package %{nil}
%global __os_install_post %{nil}
%global _build_id_links none
Name: pitaya
Version: ${version/-/\~}
Release: 1
Summary: Local-first Markdown workspace
License: AGPL-3.0-or-later
URL: https://github.com/pitaya-md/pitaya
Requires: (vulkan-loader or libglvnd-egl)
Recommends: mesa-vulkan-drivers
Recommends: xdg-desktop-portal
Recommends: xdg-utils

%description
Notes are plain Markdown files in a folder of your own.

%install
mkdir -p "%{buildroot}"
cp -a "$package/usr" "%{buildroot}/usr"

%files
%defattr(-,root,root)
/usr/bin/pitaya
/usr/share/applications/$id.desktop
/usr/share/icons/hicolor/*/apps/$id.png
%dir /usr/share/doc/pitaya
%license /usr/share/doc/pitaya/Licenses.txt
SPEC
rpmbuild -bb --quiet --target x86_64 \
	--define "_topdir $work/rpm" \
	--define "_binary_payload w19.zstdio" \
	"$work/pitaya.spec"
install -m 644 "$work"/rpm/RPMS/x86_64/*.rpm "$output/$name.rpm"

glibc="$(objdump -T "$package/usr/bin/pitaya" | grep -o 'GLIBC_[0-9.]*' | sort -uV | tail -1)"
echo "runs on systems with $glibc or later"
sha256sum "$output/$name.AppImage" "$output/$name.deb" "$output/$name.rpm" \
	"$output/$name.symbols.gz"
