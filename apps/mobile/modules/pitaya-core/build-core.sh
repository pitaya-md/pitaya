#!/usr/bin/env bash
# Builds crates/mobile_core for the app. Xcode and Gradle run it before they compile the module.
#
#   build-core.sh ios               reads the variables of Xcode
#   build-core.sh android FOLDER    reads CONFIGURATION, ARCHS, NDK and MIN_SDK
#   build-core.sh bindings          writes the Swift and Kotlin side again, after a change to what
#                                   the crate exports
set -euo pipefail

module="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
root="$(cd "$module/../../../.." && pwd)"
export PATH="${CARGO_HOME:-$HOME/.cargo}/bin:${BUN_INSTALL:-$HOME/.bun}/bin:$PATH"
cd "$root"

if ! command -v rustup >/dev/null; then
	echo "error: Pitaya's core is written in Rust. Install it from https://rustup.rs" >&2
	exit 1
fi

target_directory="$(cargo metadata --no-deps --format-version 1 |
	sed -E 's/.*"target_directory":"([^"]*)".*/\1/')"

# Debug builds are optimized too, because the core is too slow without.
case "${CONFIGURATION:-Release}" in
Debug) profile=preview ;;
*) profile=mobile ;;
esac

build() {
	local target="$1" kind="$2" engine
	rustup target add "$target"
	engine="$("$root/scripts/plugin-engine/fetch.sh" "$target")"
	cargo rustc --locked -p mobile_core --lib --crate-type "$kind" --profile "$profile" \
		--target "$target" --config "$engine"
}

# React Native has a Hermes of another version in the same app, and the linker keeps one copy of each
# inline C++ function that both define. So the core becomes one object that shows only what Swift calls.
hide_engine() {
	local library="$1" output="$2" platform=ios symbol exported=()
	[ "$PLATFORM_NAME" != iphonesimulator ] || platform=ios-simulator
	grep -oE '(uniffi|ffi)_mobile_core_[a-z0-9_]+' "$module/ios/generated/mobile_coreFFI.h" |
		sed 's/^/_/' | sort -u >"$output.symbols"
	while read -r symbol; do exported+=(-u "$symbol"); done <"$output.symbols"
	ld -r -arch arm64 -platform_version "$platform" "$IPHONEOS_DEPLOYMENT_TARGET" "$SDK_VERSION" \
		-exported_symbols_list "$output.symbols" "${exported[@]}" "$library" -o "$output.o"
	libtool -static -o "$output" "$output.o"
}

build_ios() {
	local output="$PODS_CONFIGURATION_BUILD_DIR/PitayaCoreRust" libraries=() arch target
	# Xcode sets these for the phone, and Cargo also compiles programs that run on the Mac.
	unset SDKROOT LIBRARY_PATH CPATH
	mkdir -p "$output"
	for arch in $ARCHS; do
		case "$PLATFORM_NAME-$arch" in
		iphoneos-arm64) target=aarch64-apple-ios ;;
		iphonesimulator-arm64) target=aarch64-apple-ios-sim ;;
		*)
			echo "error: the core has no build for $PLATFORM_NAME on $arch" >&2
			exit 1
			;;
		esac
		build "$target" staticlib
		hide_engine "$target_directory/$target/$profile/libmobile_core.a" "$output/$target.a"
		libraries+=("$output/$target.a")
	done
	lipo -create "${libraries[@]}" -output "$output/libmobile_core.a"
}

build_android() {
	local output="$1" arch target clang tools variable
	tools="$(echo "$NDK"/toolchains/llvm/prebuilt/*/bin)"
	rm -rf "${output:?}"/*
	for arch in $ARCHS; do
		case "$arch" in
		arm64-v8a) target=aarch64-linux-android clang=$target ;;
		x86_64) target=x86_64-linux-android clang=$target ;;
		*)
			echo "The core has no build for $arch" >&2
			exit 1
			;;
		esac
		variable="${target//-/_}"
		export "CC_$variable=$tools/$clang$MIN_SDK-clang" "AR_$variable=$tools/llvm-ar"
		variable="$(tr '[:lower:]' '[:upper:]' <<<"$variable")"
		export "CARGO_TARGET_${variable}_LINKER=$tools/$clang$MIN_SDK-clang"
		# Phones with memory pages of 16 KB refuse libraries that are aligned to 4 KB.
		export "CARGO_TARGET_${variable}_RUSTFLAGS=-Clink-arg=-Wl,-z,max-page-size=16384"
		build "$target" cdylib
		mkdir -p "$output/$arch"
		"$tools/llvm-strip" --strip-unneeded "$target_directory/$target/$profile/libmobile_core.so" \
			-o "$output/$arch/libmobile_core.so"
	done
}

write_bindings() {
	local library generate=(cargo run --locked -p mobile_core --features bindgen --bin uniffi-bindgen --
		generate --no-format)
	cargo build --locked -p mobile_core --lib
	library="$(find "$target_directory/debug" -maxdepth 1 -name 'libmobile_core.so' -o \
		-maxdepth 1 -name 'libmobile_core.dylib' | head -n 1)"
	"${generate[@]}" --language swift --out-dir "$module/ios/generated" "$library"
	rm "$module/ios/generated/mobile_coreFFI.modulemap"
	"${generate[@]}" --language kotlin --out-dir "$module/android/src/main/java" "$library"
}

case "${1:-}" in
ios) build_ios ;;
android) build_android "$2" ;;
bindings) write_bindings ;;
*)
	echo "Use: build-core.sh ios|android FOLDER|bindings" >&2
	exit 1
	;;
esac
