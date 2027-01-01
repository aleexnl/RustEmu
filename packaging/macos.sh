#!/bin/bash
# Run from the repository root on macOS with Xcode command line tools.
set -euo pipefail
out=target/dist
app="$out/RustEmu.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
version=$(cargo metadata --locked --no-deps --format-version 1 | python3 -c 'import json,sys; print(json.load(sys.stdin)["packages"][0]["version"])')
rustup target add aarch64-apple-darwin x86_64-apple-darwin
cargo build --locked --release --target aarch64-apple-darwin --target x86_64-apple-darwin
exe="$app/Contents/MacOS/rustemu"
lipo -create target/{aarch64,x86_64}-apple-darwin/release/rustemu -output "$exe"
lipo "$exe" -verify_arch arm64 x86_64
lipo "$exe" -archs
cp LICENSE README.md "$app/Contents/Resources/"
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0">
<dict>
  <key>CFBundleExecutable</key><string>rustemu</string>
  <key>CFBundleIdentifier</key><string>org.rustemu.desktop</string>
  <key>CFBundleName</key><string>RustEmu</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>$version</string>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST
plutil -lint "$app/Contents/Info.plist"
codesign --force --sign - "$app"
codesign --verify --strict "$app"
"$exe" --help
ditto -c -k --keepParent "$app" "$out/rustemu-macos-universal.zip"
