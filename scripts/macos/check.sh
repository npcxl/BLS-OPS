#!/bin/sh
set -eu
cd "$(dirname "$0")/../.."
temp=$(mktemp -d)
trap 'rm -f "$temp/checks"; rmdir "$temp"' EXIT
xcrun clang -fobjc-arc -fblocks -I src-tauri/macos scripts/macos/AppKitChecks.m \
  -o "$temp/checks" -framework Carbon -framework AppKit -framework Quartz -framework QuartzCore \
  -framework WebKit -framework LocalAuthentication -framework UserNotifications
"$temp/checks"
