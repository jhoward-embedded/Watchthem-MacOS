#!/usr/bin/env bash
# Builds a universal (Intel + Apple Silicon) macOS app bundle and a zip.
# Run this on a Mac with the Rust toolchain installed.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

rustup target add aarch64-apple-darwin x86_64-apple-darwin

cargo build --release --target aarch64-apple-darwin
cargo build --release --target x86_64-apple-darwin

OUT="$ROOT/build/macos"
APP="$OUT/WatchThem.app"
ZIP="$ROOT/WatchThem-macOS-universal.zip"

rm -rf "$OUT"
rm -f "$ZIP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"

lipo -create \
    "$ROOT/target/aarch64-apple-darwin/release/watchthem_macos" \
    "$ROOT/target/x86_64-apple-darwin/release/watchthem_macos" \
    -output "$APP/Contents/MacOS/watchthem_macos"
chmod +x "$APP/Contents/MacOS/watchthem_macos"

cp "$ROOT/assets/Info.plist" "$APP/Contents/Info.plist"
cp "$ROOT/assets/icon.icns" "$APP/Contents/Resources/icon.icns"

(cd "$OUT" && zip -9 -r "$ZIP" WatchThem.app)

echo "Created $ZIP"
