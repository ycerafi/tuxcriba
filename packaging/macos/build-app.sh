#!/usr/bin/env bash
set -euo pipefail

# Build a macOS .app bundle and zip it.
# Run from the repository root on macOS:
#   ./packaging/macos/build-app.sh [cargo-target-triple]
#
# Examples:
#   ./packaging/macos/build-app.sh
#   ./packaging/macos/build-app.sh aarch64-apple-darwin
#
# Outputs:
#   dist/Tuxcriba-macos-<arch>.app
#   dist/Tuxcriba-macos-<arch>.zip
#   dist/Tuxcriba-macos-<arch>.zip.sha256

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$ROOT_DIR"

TARGET_TRIPLE="${1:-}"
VERSION="$(python3 - <<'PY'
import tomllib, pathlib
data = tomllib.loads(pathlib.Path('Cargo.toml').read_text(encoding='utf-8'))
print(data['workspace']['package']['version'])
PY
)"

if [[ -n "$TARGET_TRIPLE" ]]; then
  cargo build --release -p tuxcriba-cli --target "$TARGET_TRIPLE"
  BIN_PATH="$ROOT_DIR/target/$TARGET_TRIPLE/release/tuxcriba"
  ARCH_TAG="$TARGET_TRIPLE"
else
  cargo build --release -p tuxcriba-cli
  BIN_PATH="$ROOT_DIR/target/release/tuxcriba"
  ARCH_TAG="$(uname -m)"
fi

case "$ARCH_TAG" in
  *aarch64*|*arm64*) ARCH_TAG="aarch64" ;;
  *x86_64*|*amd64*) ARCH_TAG="x86_64" ;;
esac

DIST_DIR="$ROOT_DIR/dist"
APP_NAME="Tuxcriba.app"
APP_DIR="$DIST_DIR/$APP_NAME"
ZIP_NAME="Tuxcriba-macos-${ARCH_TAG}.zip"

rm -rf "$APP_DIR"
mkdir -p "$APP_DIR/Contents/MacOS"
mkdir -p "$APP_DIR/Contents/Resources"

cp "$BIN_PATH" "$APP_DIR/Contents/MacOS/tuxcriba"
chmod 0755 "$APP_DIR/Contents/MacOS/tuxcriba"
cp "$ROOT_DIR/assets/icon.icns" "$APP_DIR/Contents/Resources/AppIcon.icns"

cat > "$APP_DIR/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key>
  <string>Tuxcriba</string>
  <key>CFBundleDisplayName</key>
  <string>Tuxcriba</string>
  <key>CFBundleIdentifier</key>
  <string>io.github.ycerafi.tuxcriba</string>
  <key>CFBundleVersion</key>
  <string>${VERSION}</string>
  <key>CFBundleShortVersionString</key>
  <string>${VERSION}</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>CFBundleExecutable</key>
  <string>tuxcriba</string>
  <key>CFBundleIconFile</key>
  <string>AppIcon</string>
  <key>LSMinimumSystemVersion</key>
  <string>11.0</string>
  <key>NSHighResolutionCapable</key>
  <true/>
  <key>CFBundleDocumentTypes</key>
  <array>
    <dict>
      <key>CFBundleTypeName</key>
      <string>Tuxcriba Manuscript</string>
      <key>CFBundleTypeRole</key>
      <string>Editor</string>
      <key>LSHandlerRank</key>
      <string>Owner</string>
      <key>LSItemContentTypes</key>
      <array>
        <string>io.github.ycerafi.tuxcriba.manuscript</string>
      </array>
      <key>CFBundleTypeExtensions</key>
      <array>
        <string>tux</string>
      </array>
    </dict>
  </array>
  <key>UTExportedTypeDeclarations</key>
  <array>
    <dict>
      <key>UTTypeIdentifier</key>
      <string>io.github.ycerafi.tuxcriba.manuscript</string>
      <key>UTTypeDescription</key>
      <string>Tuxcriba Manuscript</string>
      <key>UTTypeConformsTo</key>
      <array>
        <string>public.data</string>
        <string>com.pkware.zip-archive</string>
      </array>
      <key>UTTypeTagSpecification</key>
      <dict>
        <key>public.filename-extension</key>
        <array>
          <string>tux</string>
        </array>
      </dict>
    </dict>
  </array>
</dict>
</plist>
PLIST

mkdir -p "$DIST_DIR"
(
  cd "$DIST_DIR"
  ditto -c -k --sequesterRsrc --keepParent "$APP_NAME" "$ZIP_NAME"
  shasum -a 256 "$ZIP_NAME" > "$ZIP_NAME.sha256"
)

echo "Created $DIST_DIR/$ZIP_NAME"
