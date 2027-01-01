#!/usr/bin/env bash
# Builds Hermes, which runs the plugins, for phones. `rusty_hermes` only publishes it for computers.
# Run it again when the version of `rusty_hermes` changes, then publish what it makes as README.md
# says.
#
#   build.sh android FOLDER    needs ANDROID_NDK, CMake and a C++ compiler
#   build.sh ios FOLDER        needs a Mac with Xcode, and CMake
set -euo pipefail

version=0.5.4
commit=5f7a0bea3e73066a2bc24cae849b146181c1cac8
platform="${1:-}"
case "$platform" in
android | ios) ;;
*)
	echo "Use: build.sh android|ios FOLDER" >&2
	exit 1
	;;
esac
mkdir -p "${2:?the folder for the archives}"
output="$(cd "$2" && pwd)"
jobs="$(getconf _NPROCESSORS_ONLN)"
work="${PLUGIN_ENGINE_WORK:-$(mktemp -d)}"

# Two copies of JSI meet in the iPhone app, this one and the one of React Native.
rename=-Dfacebook=pitaya_facebook
options=(
	-DCMAKE_BUILD_TYPE=RelWithDebInfo
	"-DCMAKE_CXX_FLAGS=$rename"
	-DBUILD_SHARED_LIBS=OFF
	-DHERMES_BUILD_SHARED_JSI=OFF
	-DHERMES_BUILD_APPLE_FRAMEWORK=OFF
	-DHERMES_ENABLE_EH_RTTI=ON
	# A plugin without memory gets an error, and the app goes on.
	-DHERMESVM_EXCEPTION_ON_OOM=ON
	-DHERMES_ENABLE_TEST_SUITE=OFF
	-DHERMES_ENABLE_NAPI=OFF
)

sources="$work/rusty_hermes"
if [ ! -d "$sources" ]; then
	git clone --quiet --depth 1 --branch "libhermes-sys/v$version" --recurse-submodules \
		--shallow-submodules https://github.com/rust-hermes/rusty_hermes.git "$sources"
fi
if [ "$(git -C "$sources" rev-parse HEAD)" != "$commit" ]; then
	echo "The tag libhermes-sys/v$version is no longer at $commit" >&2
	exit 1
fi
binding="$sources/libhermes-sys/src"
hermes="$sources/libhermes-sys/hermes"

# logged LOG COMMAND...    shows the end of the log only when the command fails
logged() {
	local log="$1"
	shift
	"$@" >>"$log" 2>&1 || {
		tail -n 40 "$log" >&2
		echo "It failed. The whole log is $log" >&2
		exit 1
	}
}

echo "Building the compilers that the engine needs"
logged "$work/host.log" cmake -S "$hermes" -B "$work/host" -DCMAKE_BUILD_TYPE=Release \
	-DHERMES_ENABLE_TEST_SUITE=OFF -DHERMES_ENABLE_NAPI=OFF
logged "$work/host.log" cmake --build "$work/host" --parallel "$jobs" --target hermesc shermes

# build TARGET ARCHIVER STRIP COMPILER...    CMAKE_OPTIONS has what only this target needs
build() {
	local target="$1" archiver="$2" strip="$3" name file
	shift 3
	local folder="$work/$target" package="$work/$target/package" log="$work/$target.log"
	echo "Building the engine for $target"
	logged "$log" cmake -S "$hermes" -B "$folder" "${options[@]}" "${cmake_options[@]}" \
		"-DIMPORT_HOST_COMPILERS=$work/host/ImportHostCompilers.cmake"
	logged "$log" cmake --build "$folder" --parallel "$jobs" --target hermesvm_a compileJS

	rm -rf "$package"
	mkdir -p "$package/objects"
	for file in "$binding"/*.cc; do
		"$@" -std=c++17 "$rename" -O2 -DNDEBUG -fexceptions -frtti -fPIC -fvisibility=hidden \
			-ffunction-sections -fdata-sections -I"$hermes/API" -I"$hermes/API/jsi" \
			-I"$hermes/public" -I"$hermes/include" -I"$binding" \
			-c "$file" -o "$package/objects/$(basename "$file" .cc).o"
	done
	"$archiver" rcs "$package/libhermes_binding.a" "$package"/objects/*.o
	rm -r "$package/objects"
	for name in hermesvm_a compileJS jsi boost_context; do
		cp "$(find "$folder" -name "lib$name.a" -not -path "$package/*" | head -n 1)" "$package"
		"$strip" -S "$package/lib$name.a"
	done

	mkdir "$package/licenses"
	cp "$sources/LICENSE" "$package/licenses/rusty_hermes.txt"
	cp "$hermes/LICENSE" "$package/licenses/hermes.txt"
	cp "$hermes/external/llvh/LICENSE.txt" "$package/licenses/llvm.txt"
	cp "$hermes/include/hermes/Regex/LICENSE.TXT" "$package/licenses/llvm-regex.txt"
	cp "$hermes/external/boost/boost_1_86_0/LICENSE_1_0.txt" "$package/licenses/boost.txt"
	sed -n '/^\/\*/,/\*\//p;/\*\//q' "$hermes/external/dtoa/dtoa.c" >"$package/licenses/dtoa.txt"
	tar -czf "$output/libhermes-$version-$target.tar.gz" -C "$package" .
}

build_android() {
	local tools abi target
	tools="$(echo "${ANDROID_NDK:?the folder of the Android NDK}"/toolchains/llvm/prebuilt/*/bin)"
	for abi in arm64-v8a x86_64; do
		case "$abi" in
		arm64-v8a) target=aarch64-linux-android ;;
		x86_64) target=x86_64-linux-android ;;
		esac
		cmake_options=(
			"-DCMAKE_TOOLCHAIN_FILE=$ANDROID_NDK/build/cmake/android.toolchain.cmake"
			"-DANDROID_ABI=$abi"
			-DANDROID_PLATFORM=android-24
			-DANDROID_STL=c++_shared
			# Its own tables, because those of Java need a library of React Native.
			-DHERMES_UNICODE_LITE=ON
		)
		build "$target" "$tools/llvm-ar" "$tools/llvm-strip" "$tools/${target}24-clang++"
	done
}

build_ios() {
	local sdk target triple
	for sdk in iphoneos iphonesimulator; do
		case "$sdk" in
		iphoneos) target=aarch64-apple-ios triple=arm64-apple-ios16.4 ;;
		iphonesimulator) target=aarch64-apple-ios-sim triple=arm64-apple-ios16.4-simulator ;;
		esac
		cmake_options=(
			"-DHERMES_APPLE_TARGET_PLATFORM=$sdk"
			-DCMAKE_OSX_ARCHITECTURES=arm64
			-DCMAKE_OSX_DEPLOYMENT_TARGET=16.4
		)
		build "$target" "$(xcrun --find ar)" "$(xcrun --find strip)" \
			xcrun --sdk "$sdk" clang++ -target "$triple"
	done
}

"build_$platform"
(
	cd "$output"
	shasum -a 256 libhermes-"$version"-*.tar.gz
)
