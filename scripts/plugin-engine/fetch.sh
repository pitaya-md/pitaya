#!/usr/bin/env bash
# Gets the Hermes that build.sh made for a phone, and prints the Cargo configuration that links it:
#
#   cargo build -p plugin_host --target "$target" --config "$(scripts/plugin-engine/fetch.sh "$target")"
#
# With it, Cargo skips the build script of `libhermes-sys` for the phone alone. The programs that run
# on the computer during the build keep the engine of the computer.
set -euo pipefail

version=0.5.4
target="$1"
folder="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
archive="libhermes-$version-$target.tar.gz"
release="https://github.com/pitaya-md/pitaya/releases/download/plugin-engine-$version"
cache="${XDG_CACHE_HOME:-$HOME/.cache}/pitaya/plugin-engine"

line="$(grep "  $archive\$" "$folder/archives.sha256")" || {
	echo "There is no plugin engine $version for $target" >&2
	exit 1
}
expected="${line%% *}"
engine="$cache/$expected"

if [ ! -d "$engine" ]; then
	mkdir -p "$cache"
	partial="$(mktemp -d "$cache/partial.XXXXXX")"
	trap 'rm -rf "$partial"' EXIT
	curl --fail --location --silent --show-error --retry 3 \
		--output "$partial/$archive" "${PLUGIN_ENGINE_MIRROR:-$release}/$archive"
	(cd "$partial" && shasum -a 256 --check --status <<<"$line") || {
		echo "$archive is not the one of archives.sha256" >&2
		exit 1
	}
	mkdir "$partial/engine"
	tar -xzf "$partial/$archive" -C "$partial/engine"
	# Another build may have put it there meanwhile.
	mv "$partial/engine" "$engine" 2>/dev/null || [ -d "$engine" ]
fi

case "$target" in
*-apple-*) system='"c++", "framework=CoreFoundation"' ;;
*-android) system='"c++_shared", "log"' ;;
esac
cat >"$engine/cargo.toml" <<TOML
[target.$target.hermes]
rustc-link-search = ["native=$engine"]
rustc-link-lib = [
	"static=hermes_binding",
	"static=compileJS",
	"static=hermesvm_a",
	"static=jsi",
	"static=boost_context",
	$system,
]
TOML
echo "$engine/cargo.toml"
