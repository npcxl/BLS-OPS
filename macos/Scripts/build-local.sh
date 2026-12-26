#!/bin/bash
# Local testing on an Apple Silicon or Intel Mac. Never submit this build for distribution.
set -euo pipefail
cd "$(dirname "$0")/../.."
if [[ "${1:-}" != "--reuse-rust" ]]; then
  macos/Scripts/build-rust.sh
fi
verify_universal_binary() {
  local slices
  slices=" $(xcrun lipo -archs "$1") "
  [[ "$slices" == *" arm64 "* && "$slices" == *" x86_64 "* ]]
}
verify_universal_binary macos/Frameworks/libops_ffi.a
out="${WORK_LOCAL_OUT:-$PWD/target/macos-local}"
derived="${WORK_DERIVED_DATA:-$out/DerivedData}"
packages="${WORK_PACKAGES:-$out/Packages}"
mkdir -p "$out"
# Sparkle has a separate signing identity in an ad hoc build. Only local
# builds disable the hardened runtime. package-dmg.sh always enables it.
xcodebuild -project macos/BLSWork.xcodeproj -scheme BLSWork -configuration Release \
  -destination 'generic/platform=macOS' -derivedDataPath "$derived" \
  -clonedSourcePackagesDirPath "$packages" -onlyUsePackageVersionsFromResolvedFile \
  ARCHS="arm64 x86_64" ONLY_ACTIVE_ARCH=NO CODE_SIGN_IDENTITY=- CODE_SIGN_STYLE=Manual \
  ENABLE_HARDENED_RUNTIME=NO build
app="$derived/Build/Products/Release/BLSWork.app"
codesign --verify --deep --strict "$app"
verify_universal_binary "$app/Contents/MacOS/BLSWork"
ditto -c -k --sequesterRsrc --keepParent "$app" "$out/BLSWork-macOS-universal.zip"
printf 'App: %s\nZIP: %s/BLSWork-macOS-universal.zip\n' "$app" "$out"
