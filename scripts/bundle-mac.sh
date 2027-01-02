#!/usr/bin/env bash
# Makes a signed Pitaya.app.
#   scripts/bundle-mac.sh <binary> <output folder> <commit>
#     An app to try, next to an installed Pitaya and signed for this computer only.
#   scripts/bundle-mac.sh <binary> <output folder> <commit> <licences> <signing identity>
#     The app of a release. The identity is the name of a certificate in the keychain, or - for none.
set -euo pipefail

[ $# -eq 3 ] || [ $# -eq 5 ] || {
	sed -n '2,6s/^# //p' "$0" >&2
	exit 2
}
binary=$1
app=$2/Pitaya.app
commit=$3
licenses=${4:-}
identity=${5:--}
root="$(cd "$(dirname "$0")/.." && pwd)"
version="$(sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\(.*\)"/\1/p' "$root/Cargo.toml")"

if [ -n "$licenses" ]; then
	identifier=app.pitaya.desktop
	scheme=pitaya
else
	identifier=app.pitaya.preview
	scheme=pitaya-preview
fi

rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
install -m 755 "$binary" "$app/Contents/MacOS/pitaya"
install -m 644 "$root/scripts/packaging/mac/Pitaya.icns" "$app/Contents/Resources/Pitaya.icns"
cat >"$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>CFBundleDocumentTypes</key>
	<array>
		<dict>
			<key>CFBundleTypeName</key>
			<string>Markdown</string>
			<key>CFBundleTypeRole</key>
			<string>Editor</string>
			<key>LSHandlerRank</key>
			<string>Alternate</string>
			<key>LSItemContentTypes</key>
			<array>
				<string>net.daringfireball.markdown</string>
			</array>
		</dict>
	</array>
	<key>CFBundleExecutable</key>
	<string>pitaya</string>
	<key>CFBundleIconFile</key>
	<string>Pitaya</string>
	<key>CFBundleIdentifier</key>
	<string>$identifier</string>
	<key>CFBundleLocalizations</key>
	<array>
		<string>en</string>
		<string>pt-BR</string>
	</array>
	<key>CFBundleName</key>
	<string>Pitaya</string>
	<key>CFBundlePackageType</key>
	<string>APPL</string>
	<key>CFBundleShortVersionString</key>
	<string>$version</string>
	<key>CFBundleURLTypes</key>
	<array>
		<dict>
			<key>CFBundleURLName</key>
			<string>$identifier</string>
			<key>CFBundleURLSchemes</key>
			<array>
				<string>$scheme</string>
			</array>
		</dict>
	</array>
	<key>CFBundleVersion</key>
	<string>$version</string>
	<key>LSApplicationCategoryType</key>
	<string>public.app-category.productivity</string>
	<key>NSHighResolutionCapable</key>
	<true/>
	<key>PitayaCommit</key>
	<string>$commit</string>
	<key>UTImportedTypeDeclarations</key>
	<array>
		<dict>
			<key>UTTypeConformsTo</key>
			<array>
				<string>public.utf8-plain-text</string>
			</array>
			<key>UTTypeDescription</key>
			<string>Markdown</string>
			<key>UTTypeIdentifier</key>
			<string>net.daringfireball.markdown</string>
			<key>UTTypeTagSpecification</key>
			<dict>
				<key>public.filename-extension</key>
				<array>
					<string>md</string>
					<string>markdown</string>
				</array>
				<key>public.mime-type</key>
				<array>
					<string>text/markdown</string>
				</array>
			</dict>
		</dict>
	</array>
</dict>
</plist>
PLIST

# The icon with a dark version, which Pitaya.icns cannot have.
partial="$(mktemp -d)"
trap 'rm -rf "$partial"' EXIT
if xcrun actool "$root/apps/mobile/assets/icon.icon" --compile "$app/Contents/Resources" \
	--app-icon icon --platform macosx --target-device mac \
	--minimum-deployment-target "${MACOSX_DEPLOYMENT_TARGET:-12.0}" \
	--output-partial-info-plist "$partial/icon.plist" --errors --warnings &&
	[ -f "$app/Contents/Resources/Assets.car" ]; then
	plutil -insert CFBundleIconName -string icon "$app/Contents/Info.plist"
elif [ -n "$licenses" ]; then
	echo "actool did not make the icon" >&2
	exit 1
else
	echo "::warning::actool did not make the icon, so this app has no dark one"
fi

signing=(--force --sign "$identity")
if [ -n "$licenses" ]; then
	install -m 644 "$licenses" "$app/Contents/Resources/Licenses.txt"
	plutil -insert LSMinimumSystemVersion -string "$MACOSX_DEPLOYMENT_TARGET" "$app/Contents/Info.plist"
fi
if [ "$identity" != - ]; then
	signing+=(--options runtime --timestamp)
fi

plutil -lint "$app/Contents/Info.plist"
codesign "${signing[@]}" "$app"
codesign --verify --strict --verbose=2 "$app"
lipo -archs "$app/Contents/MacOS/pitaya"
