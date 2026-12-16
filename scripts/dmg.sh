#!/bin/sh
# Pack target/Termi.app (see scripts/bundle.sh) into target/Termi-v<version>.dmg:
# a disk image with the app and a shortcut to /Applications to drag it onto.
# macOS only.
set -eu
cd "$(dirname "$0")/.."
app=target/Termi.app
if [ ! -d "$app" ]; then
  echo "$app is missing: run scripts/bundle.sh first" >&2
  exit 1
fi
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
dmg=target/Termi-v$version.dmg
stage=target/dmg
rm -rf "$stage" "$dmg"
mkdir -p "$stage"
# ditto keeps the signature of the bundle intact.
ditto "$app" "$stage/Termi.app"
ln -s /Applications "$stage/Applications"
hdiutil create -volname Termi -srcfolder "$stage" -format UDZO -ov "$dmg" >/dev/null
rm -rf "$stage"
echo "$dmg is ready"
