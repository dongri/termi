#!/bin/sh
# Build Termi and wrap it as target/Termi.app, so that macOS shows the name,
# the icon and the About panel of the app. Run it with `open target/Termi.app`.
# Pass `debug` to bundle the debug build instead of a release build, or
# `universal` for a release build that runs on both Apple Silicon and Intel
# (needs `rustup target add aarch64-apple-darwin x86_64-apple-darwin`).
# Set CODESIGN_IDENTITY to sign with a certificate instead of ad hoc.
set -eu
cd "$(dirname "$0")/.."
profile=${1:-release}
case "$profile" in
  release)
    cargo build --release
    binary=target/release/Termi
    ;;
  debug)
    cargo build
    binary=target/debug/Termi
    ;;
  universal)
    cargo build --release --target aarch64-apple-darwin
    cargo build --release --target x86_64-apple-darwin
    binary=target/universal/Termi
    mkdir -p target/universal
    lipo -create -output "$binary" \
      target/aarch64-apple-darwin/release/Termi \
      target/x86_64-apple-darwin/release/Termi
    ;;
  *)
    echo "usage: $0 [release|debug|universal]" >&2
    exit 1
    ;;
esac
app=target/Termi.app
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$binary" "$app/Contents/MacOS/Termi"
# Termi.icns is the icon for older macOS, Assets.car the Liquid Glass icon for
# macOS 26 and later.
cp assets/Termi.icns "$app/Contents/Resources/Termi.icns"
cp assets/Assets.car "$app/Contents/Resources/Assets.car"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>Termi</string>
  <key>CFBundleDisplayName</key><string>Termi</string>
  <key>CFBundleIdentifier</key><string>org.dongri.termi</string>
  <key>CFBundleExecutable</key><string>Termi</string>
  <key>CFBundleIconFile</key><string>Termi</string>
  <key>CFBundleIconName</key><string>Termi</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleVersion</key><string>$version</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSSupportsAutomaticGraphicsSwitching</key><true/>
  <key>NSAppleEventsUsageDescription</key><string>A program running in Termi wants to control another app.</string>
  <key>NSCameraUsageDescription</key><string>A program running in Termi wants to use the camera.</string>
  <key>NSMicrophoneUsageDescription</key><string>A program running in Termi wants to use the microphone.</string>
  <key>NSContactsUsageDescription</key><string>A program running in Termi wants to read your contacts.</string>
  <key>NSCalendarsFullAccessUsageDescription</key><string>A program running in Termi wants to read your calendars.</string>
  <key>NSLocationUsageDescription</key><string>A program running in Termi wants to know your location.</string>
  <key>NSPhotoLibraryUsageDescription</key><string>A program running in Termi wants to read your photo library.</string>
</dict>
</plist>
PLIST
# macOS only applies the Liquid Glass icon in Assets.car to a signed bundle.
# The default is an ad-hoc signature, which is only good for this Mac. Set
# CODESIGN_IDENTITY to a "Developer ID Application: ..." certificate to sign a
# build for distribution: that adds the hardened runtime and a secure
# timestamp, which notarization asks for.
#
# macOS holds the terminal responsible for what the programs inside it ask for,
# and under the hardened runtime it only lets them ask for the camera, the
# microphone, Apple Events and the like when the terminal carries the matching
# entitlement and usage description.
identity=${CODESIGN_IDENTITY:--}
set -- --force --sign "$identity" --entitlements assets/Termi.entitlements
if [ "$identity" != - ]; then
  set -- "$@" --options runtime --timestamp
fi
codesign "$@" "$app"
echo "$app is ready: open $app"
