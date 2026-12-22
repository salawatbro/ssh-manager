#!/bin/sh
# Builds target/Zish-<version>-<arch>.dmg: Zish.app beside a link to
# Applications, to drag it there.
#
# The app is signed ad hoc, not with a Developer ID, and not notarized: on
# another Mac the user has to allow it once, see "Installing" in README.md.
set -eu
cd "$(dirname "$0")/.."

version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
plist=$(plutil -extract CFBundleShortVersionString raw build/darwin/Info.plist)
if [ "$version" != "$plist" ]; then
    echo "Cargo.toml says $version, build/darwin/Info.plist says $plist." >&2
    exit 1
fi

build/bundle.sh

dmg="target/Zish-$version-$(uname -m).dmg"
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
# ditto keeps the signature's extended attributes; cp may not.
ditto target/Zish.app "$stage/Zish.app"
ln -s /Applications "$stage/Applications"
hdiutil create -quiet -ov -volname Zish -fs HFS+ -format UDZO \
    -srcfolder "$stage" "$dmg"
hdiutil verify -quiet "$dmg"
echo "$dmg"
shasum -a 256 "$dmg"
