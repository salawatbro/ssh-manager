#!/bin/sh
# Builds Zish.app into target/. Notifications, Wi-Fi rules and "Open at login"
# work only from the app, not under `cargo app`.
#
#   build/bundle.sh          the release build
#   build/bundle.sh --debug  a quicker, unoptimized one
#
# It is signed ad hoc, for this Mac only: a build for other people needs a
# Developer ID and notarization.
set -eu
cd "$(dirname "$0")/.."

profile=release
if [ "${1:-}" = --debug ]; then
    profile=debug
fi
if [ "$profile" = release ]; then
    cargo build -p zish-app --release
else
    cargo build -p zish-app
fi

app=target/Zish.app
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp build/darwin/Info.plist "$app/Contents/"
cp build/darwin/icons.icns "$app/Contents/Resources/"
cp "target/$profile/zish" "$app/Contents/MacOS/"
codesign --force --sign - "$app"
codesign --verify --strict "$app"
echo "$app"
