#!/bin/bash
# Release only. This script submits the signed DMG to Apple's notary service.
set -euo pipefail
cd "$(dirname "$0")/../.."
: "${DEVELOPER_ID_APPLICATION:?Set the Developer ID Application certificate name}"
: "${TEAM_ID:?Set the Apple developer team identifier}"
: "${NOTARY_PROFILE:?Set the stored notarytool Keychain profile name}"
: "${SPARKLE_FEED_URL:?Set the HTTPS appcast URL}"
: "${SPARKLE_PUBLIC_KEY:?Set the public EdDSA key}"
: "${BUILD_NUMBER:?Set a monotonically increasing CFBundleVersion}"
[[ "$SPARKLE_FEED_URL" == https://* && "$BUILD_NUMBER" =~ ^[1-9][0-9]*$ ]] || {
  echo "Invalid Sparkle URL or build number" >&2
  exit 2
}
version="$(node -p 'require("./package.json").version')"
out="$PWD/target/macos-release"
dmg="$out/BLSWork-$version-$BUILD_NUMBER.dmg"
[[ ! -e "$dmg" ]] || { echo "Refusing to replace $dmg" >&2; exit 2; }
mkdir -p "$out"
macos/Scripts/build-rust.sh
xcodebuild -project macos/BLSWork.xcodeproj -scheme BLSWork -configuration Release \
  -destination 'generic/platform=macOS' -derivedDataPath "$out/DerivedData" \
  -onlyUsePackageVersionsFromResolvedFile ARCHS="arm64 x86_64" ONLY_ACTIVE_ARCH=NO \
  CODE_SIGN_STYLE=Manual DEVELOPMENT_TEAM="$TEAM_ID" CODE_SIGN_IDENTITY="$DEVELOPER_ID_APPLICATION" \
  ENABLE_HARDENED_RUNTIME=YES OTHER_CODE_SIGN_FLAGS=--timestamp \
  SPARKLE_FEED_URL="$SPARKLE_FEED_URL" SPARKLE_PUBLIC_KEY="$SPARKLE_PUBLIC_KEY" \
  CURRENT_PROJECT_VERSION="$BUILD_NUMBER" MARKETING_VERSION="$version" build
app="$out/DerivedData/Build/Products/Release/BLSWork.app"
codesign --verify --deep --strict --verbose=2 "$app"
slices=" $(xcrun lipo -archs "$app/Contents/MacOS/BLSWork") "
[[ "$slices" == *" arm64 "* && "$slices" == *" x86_64 "* ]]
[[ "$(plutil -extract SUFeedURL raw "$app/Contents/Info.plist")" == "$SPARKLE_FEED_URL" ]]
[[ "$(plutil -extract SUPublicEDKey raw "$app/Contents/Info.plist")" == "$SPARKLE_PUBLIC_KEY" ]]
stage="$(mktemp -d "$out/stage.XXXXXXXX")"
ditto "$app" "$stage/BLSWork.app"
ln -s /Applications "$stage/Applications"
hdiutil create -volname 'BLS Work' -srcfolder "$stage" -format UDZO "$dmg"
codesign --timestamp --sign "$DEVELOPER_ID_APPLICATION" "$dmg"
codesign --verify --strict "$dmg"
xcrun notarytool submit "$dmg" --keychain-profile "$NOTARY_PROFILE" --wait
xcrun stapler staple "$dmg"
xcrun stapler validate "$dmg"
# Generate a signature for the final, stapled download. Publishing is separate.
sign="${SPARKLE_SIGN_UPDATE:-$out/DerivedData/SourcePackages/artifacts/sparkle/Sparkle/bin/sign_update}"
"$sign" "$dmg" | tee "$dmg.signature"
printf 'Release ready at %s\n' "$dmg"
